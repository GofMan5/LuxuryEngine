# Статус LuxuryEngine

Дата актуального обновления: 2026-12-25. Источник истины о выполнении; [ROADMAP](ROADMAP.md) описывает будущее, [QUALITY](QUALITY.md) — gates.

## Hot-reload декларативных gameplay-правил `rules.json` v1 (`quiet-bay-beacon`, 2026-12-25)

- **Область (узкий шаг к `ADR-019`/`ADR-025`; `ADR-025` НЕ закрыт — это декларативные правила, не скриптовый язык):**
  - `crates/luxury-scene/src/rules.rs`: **полностью game-agnostic** (не знает формат `story.json`); `RulesDocument` (`schema_version = 1`, `deny_unknown_fields`, отказ на `0`/`> 1` без изменения файла), закрытые `RuleTrigger::{OnEnter, OnInteract}` и `RuleAction::{SetLight, SetBodyActive}`, лимиты (`128 KiB`, `64` правил, `8` действий/правило, `32` действий/тик), запрет дублирующихся `id`, `NaN`/`Inf`, неизвестных UUID и конфликтов с `reserved: &RuleOwnedTargets`.
  - `crates/luxury-scene/src/hot_reload.rs` (`+2` строки): `WatchKind::Rules`.
  - `crates/luxury-runtime/src/rules3d.rs`: `RulesRuntime` (`GameHooks3D`, zero alloc/lock в steady-state `on_trigger`/`on_tick`). Порядок `rules[0..N]`; **атомарность правила** (не поместилось в `MAX_ACTIONS_PER_TICK = 32` — не выполняется ни одно действие, `once`/`cooldown` не тратятся); при `swap_document` неизменённые правила (по `id` + `PartialEq`) сохраняют `once`/`cooldown`, изменённые сбрасываются; `on_restart` сбрасывает всё. **Удаление правила останавливает будущие срабатывания и НЕ откатывает уже сделанные изменения мира.**
  - `apps/player/src/story/schema.rs`: read-only accessor `StoryDocument::owned_targets()` (собирает `finale_spot_light_id`, `activate_bodies`, `deactivate_bodies`, `light_updates[].light_id`; поведение `StoryRuntime` не менялось).
  - `apps/player/src/{hot_reload,app,main,app_3d}.rs`: единая загрузка/валидация `rules.json` с `reserved` из `StoryDocument::owned_targets()` и при запуске, и в **`--validate-project`** (битый `rules.json` → ненулевой exit code с путём и причиной, без panic), `250 ms` debounced hot-reload на границе тика с сохранением Last-Known-Good при ошибке, совместная диспетчеризация `story` + `rules` в `CombinedHooks`.
  - `games/quiet-bay-beacon/rules.json`: `2` правила (`cabin_lantern_boost` на `OnInteract`, `pier_lantern_enter` на `OnEnter`) на `RadioLogTrigger` и свободных источниках света `WarmLantern_l_cabin` / `WarmLantern_l_pier_l` (`gameplay3d.rs:381-395` генерирует `OnEnter` и для `kind=interactive`).
  - **Техдолг:** `crates/luxury-runtime/src/play3d.rs` — **`1111` строк** (`> 1000` потолок по `AGENTS.md`), в этом срезе **не менялся**.
- **Проверки (`2026-12-25`):**
  - `cargo test --offline --locked -p luxury-scene --test rules`: **`2/2 PASS`** (`0.08s` — версии `0/2/99`, лимиты, дубликаты, `NaN`, конфликты с `reserved`, неизменность файла).
  - `cargo test --offline --locked -p luxury-runtime --test rules3d`: **`2/2 PASS`** (`0.09s`, `1 ignored` release benchmark).
  - `cargo test --offline --locked -p luxury-player --test rules_hot_reload`: **`5/5 PASS`** (сквозной `quiet-bay` E2E + LKG, отказ на запуске `--smoke --no-audio` с путём и причиной, оба правила `quiet-bay` срабатывают и меняют свой свет, **`--validate-project` отклоняет битый `rules.json`**, конфликт отклоняет все 4 категории `story`: `activate_bodies`, `deactivate_bodies`, `light_updates`, `finale_spot_light_id`).
  - **Бюджет `< 0.5 ms/tick` (`--release --offline --locked`, `64` правила, `10 000` тиков; `rules3d.rs` далее не менялся):**
    - `ACTIVE` (`32` реальных `SetLight`/тик): `p50=0.000300 ms`, `p95=0.000300 ms`, **`p99=0.000400 ms`**, `max=0.001200 ms` (**PASS**).
    - `IDLE` (`0` действий/тик): `p50=0.000100 ms`, `p95=0.000100 ms`, `p99=0.000100 ms`, `max=0.000300 ms`.
  - **Ручной интерактивный прогон `luxury-player --hot-reload`:** **`NOT RUN`**.
  - **Проверка `unwrap`/`expect`/`panic`/`todo!`/`unimplemented!` в production (`rules.rs`, `rules3d.rs`, `apps/player/src/hot_reload.rs`):** `0` совпадений; упоминаний `story.json`/`StoryOwnership` в `crates/luxury-scene/src/rules.rs`: `0`.

## Чистый `sync-gpu` baseline `stress_bench` на `HEAD 18fb988` (2026-12-25)

- **Конфигурация:** commit **`18fb988f1ae4750b82302182cbc3b05d738f8c69`**, `2026-12-25`, **`NVIDIA GeForce RTX 3060`**, драйвер **`621.47`**, бинарник `target/release/examples/stress_bench.exe` (`--offline --locked`, `7 557 120` B), режим **`--sync-gpu --no-heavy-cap --frames 600 --warmup 60`** (`3` прогона на тир и бэкенд, чередование `dx12`/`vulkan`, `nvidia-smi` до/после каждого прогона, повтор `[BUSY GPU]` до 2 раз). **`total_frame_ms` — сумма амортизированных GPU-проходов (`sum(ms_per_frame)`), не wall-clock время кадра.**
- **Покрытие:** **30/30** принятых прогонов — `status=FULL`, `unique_profiles=600/600`, `ShadowC2=150/600`, `ShadowC3=75/600`.
- **Обозначения:** указаны `медиана [min..max]`, `1% low` отдельно для **GPU** (`GPU_DIST`) и **CPU** (`cpu_1pct_low_fps`); в столбце `CLEAN` — число прогонов с `nvidia-smi before < 10%` из 3 (строки с `CLEAN < 3/3` помечены **`PROVISIONAL`** — **6 из 10**).
- **Ограничения интерпретации:**
  - **Частоты во время самих 600 кадров — `UNVERIFIED`:** `nvidia-smi` снимался только **до и после** каждого прогона (непрерывного сэмплирования внутри прогона не было; `2062–2092 / 8701 MHz P0` зафиксированы только в снимке `after`, причём в `highpoly_10m dx12 r2t3` после выхода частота уже упала до `337/405 MHz P8`).
  - **Вывод о малом разбросе `CLEAN` vs `BUSY GPU` — `UNVERIFIED`:** сырые логи удалены после агрегации; в таблице сохранены только общие `min..max` без разбивки на `CLEAN`/`BUSY` (исключение — контроль `highpoly_10m` DX12, где `clean-only n=2: 11.809 ms` против общей медианы `11.897 ms`).
  - **`CPU 1% low` непригоден для сравнения:** разброс достигает `8.2×` (`highpoly_10m` DX12 `41.1..337.6 FPS`, `highpoly_10m` Vulkan `119.7..402.7 FPS`, `skin_500` Vulkan `179.7..484.8 FPS`) из-за единичных пауз планировщика ОС.
  - **Чувствительность к порогу `5%`:** при 3 прогонах разброс `(max-min)/med` для `total_frame_ms` доходит до **`7.34%`** (`highpoly_10m` DX12 **`7.34%`**, `mat_1024` DX12 **`6.82%`**, `highpoly_10m` Vulkan **`5.88%`**; остальные `1.03–4.81%`), поэтому порог **`5%` для `mat_1024` DX12 и `highpoly_10m` ненадёжен**.

| Тир | Backend | `CLEAN` / Статус | `total_frame_ms` *(сумма GPU-проходов)* | GPU `p50` (ms) | GPU `p95` (ms) | GPU `p99` (ms) | GPU `avg` (ms) | GPU `max` (ms) | GPU `1% low` (FPS) | CPU `1% low` *(не для сравнения)* | `elapsed_s` (s) | `cpu_avg` (ms) |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| `tier3_5k_720p` | DX12 | `3/3` | `1.632 [1.621..1.699]` | `1.558 [1.554..1.601]` | `1.918 [1.893..2.176]` | `2.032 [2.011..2.369]` | `1.632 [1.621..1.699]` | `2.209 [2.202..2.735]` | `469.3 [402.8..470.3]` | `309.9 [213.6..329.1]` | `3.23 [3.03..3.33]` | `1.759 [1.679..1.840]` |
| `tier3_5k_720p` | Vulkan | `2/3` **`PROVISIONAL`** | `1.354 [1.344..1.358]` | `1.287 [1.256..1.294]` | `1.696 [1.653..1.704]` | `1.828 [1.790..1.857]` | `1.354 [1.344..1.358]` | `1.948 [1.900..2.077]` | `520.8 [511.4..540.5]` | `456.3 [414.1..459.5]` | `2.02 [2.01..2.03]` | `1.198 [1.171..1.201]` |
| `tier3_5k_1080p` | DX12 | `1/3` **`PROVISIONAL`** | `2.800 [2.754..2.818]` | `2.745 [2.740..2.764]` | `3.317 [3.247..3.556]` | `3.571 [3.388..4.020]` | `2.800 [2.754..2.818]` | `3.859 [3.796..4.166]` | `271.8 [244.4..285.0]` | `284.8 [270.5..347.8]` | `4.05 [3.97..4.15]` | `1.854 [1.706..1.873]` |
| `tier3_5k_1080p` | Vulkan | `1/3` **`PROVISIONAL`** | `2.174 [2.163..2.209]` | `2.096 [2.085..2.143]` | `2.664 [2.619..2.682]` | `2.913 [2.814..2.945]` | `2.174 [2.163..2.209]` | `3.104 [3.022..3.688]` | `334.7 [323.4..340.1]` | `370.2 [300.5..418.5]` | `2.86 [2.78..2.88]` | `1.429 [1.351..1.468]` |
| `mat_1024` | DX12 | `1/3` **`PROVISIONAL`** | `2.330 [2.277..2.436]` | `2.230 [2.214..2.330]` | `2.793 [2.595..2.969]` | `3.089 [2.891..3.191]` | `2.330 [2.277..2.436]` | `3.472 [3.267..3.897]` | `308.4 [283.8..328.8]` | `273.2 [195.9..287.8]` | `3.88 [3.81..4.33]` | `2.142 [2.122..2.399]` |
| `mat_1024` | Vulkan | `3/3` | `1.729 [1.674..1.740]` | `1.600 [1.595..1.601]` | `2.260 [2.073..2.301]` | `2.439 [2.250..2.467]` | `1.729 [1.674..1.740]` | `2.671 [2.598..2.754]` | `392.2 [390.0..419.1]` | `314.8 [211.3..331.7]` | `2.87 [2.73..3.10]` | `1.795 [1.675..2.193]` |
| `skin_500` | DX12 | `3/3` | `2.245 [2.137..2.245]` | `2.132 [2.075..2.132]` | `2.723 [2.454..2.778]` | `2.950 [2.663..2.979]` | `2.245 [2.137..2.245]` | `3.150 [3.046..3.214]` | `327.2 [323.4..353.8]` | `392.6 [261.3..393.3]` | `3.49 [3.48..3.70]` | `1.651 [1.564..1.809]` |
| `skin_500` | Vulkan | `1/3` **`PROVISIONAL`** | `1.769 [1.767..1.786]` | `1.648 [1.641..1.658]` | `2.212 [2.146..2.226]` | `2.466 [2.403..2.559]` | `1.769 [1.767..1.786]` | `2.983 [2.584..3.237]` | `374.9 [367.6..393.1]` | `421.6 [179.7..484.8]` | `2.72 [2.55..2.90]` | `1.368 [1.169..1.414]` |
| `highpoly_10m` *(контроль)* | DX12 | `2/3` **`PROVISIONAL`** | `11.897 [11.722..12.595]` | `11.216 [11.075..11.737]` | `15.752 [15.660..17.071]` | `17.153 [16.578..20.267]` | `11.897 [11.722..12.595]` | `18.430 [17.956..20.682]` | `56.5 [48.6..58.3]` | `80.2 [41.1..337.6]` | `9.98 [9.54..11.10]` | `1.752 [1.633..3.367]` |
| `highpoly_10m` *(контроль)* | Vulkan | `3/3` | `8.962 [8.620..9.147]` | `8.236 [7.832..8.409]` | `12.814 [12.521..13.108]` | `14.148 [13.173..15.810]` | `8.962 [8.620..9.147]` | `15.309 [15.234..18.605]` | `68.8 [58.4..70.5]` | `237.2 [119.7..402.7]` | `7.36 [7.31..7.45]` | `1.575 [1.371..1.760]` |

- **Контроль `highpoly_10m` (прошлые `CLEAN` значения: DX12 `11.903`, Vulkan `8.894 ms`):** DX12 `11.897 ms` (**`-0.05%`**, clean-only `n=2`: `11.809 ms`, `-0.79%`); Vulkan `8.962 ms` (**`+0.76%`**, `3/3 CLEAN`). Расхождений `> 5%` нет.
- **Счётчики / VRAM (`r1`, идентичны между прогонами):** `tier3_5k_720p` (`24/5/7/19`, culled `17.4%`, `rt_mib=154.22`), `tier3_5k_1080p` (`24/5/7/19`, `8.9%`, `261.16`), `mat_1024` (`4/4/5/7`, `6.5%`, `154.22`), `skin_500` (`8/0/5/10`, `0.0%`, `145.01`), `highpoly_10m` (`4/5/5/7`, `16.1%`, `154.22`).

## Постоянное исправление измерения GPU-проходов в `stress_bench` (2026-12-25)

- **Проблема (зафиксирована и закрыта):** в `unthrottled`-цикле 3-слотовое кольцо `GpuTimestampProfiler` пропускает часть кадров, а старый `runner.rs` повторно учитывал один и тот же `last_profile()` (`repeated_reads_of_same_profile_count_as_one_sample` падал: `left: 5, right: 1`). Кроме того, при `LIMITED` (`unique_profiles < measured_frames`) печатались числовые `ms_per_frame`/`total_frame_ms` (`limited_report_omits_numeric_ms_per_frame` падал), а `total_sample_ms` вводил в заблуждение, суммируя условные средние по проходам (`sum(sum_i / cnt_i)`).
- **Исправление (без блокировок в движке, без новых зависимостей, `unsafe_code = "forbid"`):**
  - `crates/luxury-render/src/graph/profiler.rs`: добавлены `GpuFrameProfile::sample_seq: u64` (`0` = профиль ещё не собран, монотонный инкремент `wrapping_add(1).max(1)` при каждом новом harvest в `begin_frame`), метод `GpuTimestampProfiler::sample_seq()` и GPU-тест `profiler_sample_seq_increments_on_harvest_only`. Профайлер движка остаётся полностью неблокирующим.
  - `crates/luxury-render/examples/stress_bench/{main,runner}.rs`: `GpuSampleAccum` учитывает каждый `sample_seq` ровно один раз; добавлены флаги `--sync-gpu` и `--no-heavy-cap` (по умолчанию остаются `unthrottled` и `heavy_frames`). В каждый отчёт пишется `mode=sync|unthrottled` (`sync` и `unthrottled` несопоставимы напрямую!), `unique_profiles=X/Y`, `coverage_pct`, статус `LIMITED` при `unique_profiles < measured_frames` (или `FULL` при `100%`).
  - В **`LIMITED`**: `ms_per_frame=N/A`, `total_frame_ms=N/A`, `gpu_cap_fps=N/A`, в `PERIODIC=` — `ms_per_frame=N/A:LIMITED` (числовым остаётся только `ms_per_sample`).
  - **`total_sample_ms` переименован в `sum_pass_means_ms`** (`sum(sum_i / cnt_i)` — сумма условных средних; НЕ покадровый итог!). Покадровый амортизированный итог `total_frame_ms` (`sum(sum_i / unique)`, равен среднему `GPU_DIST`) выводится **только в `FULL`**.
- **Как мерить правильно:**
  - Для **GPU-проходов и `total_frame_ms`:** `--release --sync-gpu --no-heavy-cap --frames 600 --warmup 60` (ожидается `unique_profiles=600/600`, `status=FULL`, `ShadowC2=150/600`, `ShadowC3=75/600` по каденсу `prepass_encode.rs:69-73`).
  - Для **CPU/pipelined throughput (`elapsed_s`, `cpu_eng`, `sub`, `enc`):** дефолтный `unthrottled` (при `status=LIMITED` числовой `ms_per_frame` не выводится).
  - Всегда записывать `nvidia-smi` перед запуском; при `util >= 10%` — метка `[BUSY GPU]`.
- **Какие старые выводы по GPU-проходам теперь `UNVERIFIED` (старые цифры не переписываются):**
  - Исторические unthrottled-сравнения `total_frame_ms` и `ms_per_frame` периодических проходов (`ShadowC2`/`ShadowC3`) в секциях ниже: миграция `wgpu 29 → 30` (строки 148–151, *частично перепроверена A/B для 4 приоритетных пар*), старые `res_4k_4x` vs `half_res_ssao` (строки 168–172), Волна 3/4 и `0.1.0-rc3` (`stress_bench` до появления `sample_seq`/`--sync-gpu`), так как в них не проверялось `unique_profiles` и возможен стробоскопический алиасинг 3-слотового кольца с каденсом `4/8` кадров. *(На A/B `wgpu 29.0.4 → 30.0.2` от 2026-12-25 приоритетные пары `highpoly_10m` и `res_4k_4x` на DX12 и Vulkan уже подтверждены в режиме `sync` `600/600`.)*
- **Верификация (`2026-12-25`):**
  - `cargo test --offline --locked -p luxury-render --example stress_bench`: **RED** (`repeated_reads`, `limited_report_omits_numeric_ms_per_frame`) → **GREEN `5/5 PASS`** (`periodic_pass_does_not_inflate_per_frame_total` подтвердил: завышает именно `sum_pass_means_ms`, а `total_frame_ms = sum(pf)` учитывает `1/4` и `1/8` точно).
  - `./tools/build.ps1 -Action verify`: **PASS** (`target/` = `7.544 GiB` после release-сборки `stress_bench`, `D:` свободно `5.19 GiB`).
  - `luxury-render --lib -- --ignored --test-threads=1`: **DX12 `13/13 PASS`** (`24.07s`), **Vulkan `13/13 PASS`** (`16.35s`) — включая новый **`profiler_sample_seq_increments_on_harvest_only`**.
  - **`highpoly_10m --release --sync-gpu --no-heavy-cap --frames 600 --warmup 60` (`RTX 3060`, проверка покрытия/каденса; абсолютные времена отмечены `[BUSY GPU]`):**
    - **DX12** (`[BUSY GPU]`, `35%`, `31.20 W`, `1125/5001 MHz`): `unique_profiles=600/600` (`100.0%`, `status=FULL`), **`sum_pass_means_ms=22.715`**, **`total_frame_ms=17.035`** (= `GPU_DIST avg=17.035`; разница `5.680 ms` = `(3.585-0.896)+(3.418-0.427)` невыполненных `3/4` `ShadowC2` и `7/8` `ShadowC3`), **`ShadowC2=150/600`**, **`ShadowC3=75/600`**.
    - **Vulkan** (`[BUSY GPU]`, `32%`, `30.70 W`, `945/5001 MHz`): `unique_profiles=600/600` (`100.0%`, `status=FULL`), **`sum_pass_means_ms=18.326`**, **`total_frame_ms=12.642`** (= `GPU_DIST avg=12.642`; разница `5.684 ms` = `(3.478-0.869)+(3.514-0.439)`), **`ShadowC2=150/600`**, **`ShadowC3=75/600`**.
    - *(Чистые `[CLEAN]` времена `highpoly_10m` `600/600` были сняты ранее в этом же срезе: DX12 `7%` → `11.903 ms`, Vulkan `5%` → `8.894 ms`.)*
  - **Smoke дефолтного `unthrottled` DX12 (`heavy_frames=60`, `[BUSY GPU]` `82%`):** `mode=unthrottled unique_profiles=5/60 coverage_pct=8.3 status=LIMITED sum_pass_means_ms=23.381 total_frame_ms=N/A gpu_cap_fps=N/A`, `ShadowC2:samples=2/5:ms_per_sample=3.630:ms_per_frame=N/A:LIMITED`, `ShadowC3:samples=1/5:ms_per_sample=3.655:ms_per_frame=N/A:LIMITED` (числовой `ms_per_frame` отсутствует).
  - **Примечание по `AGENTS.md`:** `crates/luxury-render/examples/stress_bench/vectors.rs` — `724` строки (`> 600` ориентира, `< 1000` жёсткого потолка; объединяет конфигурации векторов и процедурные билдеры сцен), не дробился в этом срезе.

## Чистый A/B перформанса `wgpu 29.0.4 → 30.0.2` (`ADR-026`, 2026-12-25)

- **Методика:** база `A = 674572d^` (`2323bab`, `wgpu 29.0.4`, отдельный worktree на `C:`) vs кандидат `B = 12eb4c5` (`wgpu 30.0.2`, текущий `main`). Сборка строго `--release --offline --locked`, идентичный `stress_bench` (`--frames 600 --warmup 60 --no-heavy-cap`, с `nvidia-smi` перед каждым запуском и чередованием `A/B/A/B` ×3). Критерий подтверждённой регрессии: медиана `B` хуже `A` на `> 5%` **и** диапазоны прогонов не пересекаются.
- **Корневая причина старых `+10.5%` / `+9.5%` (опровергнуты):** в неthrottled-цикле 3-слотовое кольцо `GpuTimestampProfiler` пропускает ~95% кадров и многократно перечитывает старый `last_profile()`, из-за чего периодические `ShadowC2` (раз в 4 кадра) и `ShadowC3` (раз в 8 кадров, `prepass_encode.rs:69-73`) случайно попадали или полностью исчезали (`0` сэмплов `C2/C3` в `A3 DX12`, `B1/B2 Vk`).
- **Эталонный замер `--sync-gpu` (`600/600` уникальных аппаратных GPU-таймстампов, `23/24` `[CLEAN]` `< 10%` GPU util, `RTX 3060`, счётчики `draws/indirect/pipes/bgs/upload_bytes/culled` 100% идентичны):**
  - **`highpoly_10m` DX12** (`1` `[BUSY GPU]` `A1` `21%`; остальные `CLEAN`): `A=11.656 [11.414..11.767]` vs `B=11.497 [11.415..11.607]` (**`-1.36%`**, clean-only **`-0.81%`**, `non_ov=False`; `elapsed_s` `9.39 → 9.23s`; `cpu_avg` `1.611 → 1.593 ms`; `SceneMain` `5.929 → 5.847 ms`; `HiZDownsample` `0.085 → 0.080 ms`).
  - **`res_4k_4x` Vulkan** (`6/6 CLEAN`): `A=6.171 [6.155..6.178]` vs `B=6.193 [5.999..6.473]` (**`+0.36%`**, `non_ov=False`; `SceneMain` `3.915 → 3.913 ms`, `SSAO` `1.002 → 1.013 ms`, `PostTonemap` `0.237 → 0.244 ms`). *(В unthrottled прогоне: `elapsed_s` `5.21s [4.98..5.53]` → `5.09s [5.07..5.41]`, `-2.30%`.)*
  - **`highpoly_10m` Vulkan** (`6/6 CLEAN`): `A=8.676 [8.673..8.698]` vs `B=8.716 [8.626..8.729]` (**`+0.46%`**, `non_ov=False`; `sub` `0.646 → 0.672 ms`, `+4.02%`, пересекается).
  - **`res_4k_4x` DX12** (`6/6 CLEAN`): `A=8.083 [8.071..8.262]` vs `B=8.105 [8.026..8.540]` (**`+0.27%`**, `non_ov=False`; `SceneMain` `5.885 → 5.900 ms`).
- **Вердикт:** **ни одной подтверждённой регрессии** `wgpu 29.0.4 → 30.0.2`. Все 4 приоритетные пары — паритет в пределах `±1.4%`. Временная инструментация `stress_bench` и worktree удалены, код движка не менялся.

## Опубликован unsigned prerelease `v0.2.0-rc1` (`source_vcs = 058458ca5ce3940a94601ceafc611035e3004d1f`, 2026-12-25)

- **Релиз (`isDraft=false`, `isPrerelease=true`, **`v0.1.0` остаётся `Latest` GA**):** https://github.com/GofMan5/LuxuryEngine/releases/tag/v0.2.0-rc1
- **GitHub Actions:** `release.yml` run **`51770097718`** (**PASS**, `10m42s`), `ci.yml` run **`51769790062`** (**PASS**, `2m6s`), `audit.yml` run **`51769789967`** (**PASS**, строгий `cargo audit --deny warnings`, `0` ignores).
- **SHA-256 опубликованных ассетов (`4/4` OK, `USER_ZIP_ENTRIES=18`, `FORBIDDEN=0`, `direct_external_crates=20`, `total_external_crates_win=219`, `signed=false`):**
  - `LuxuryEngine-0.2.0-rc1-windows-x64.zip` (`14 917 358` B): `88ff38d4d84060a685556c547203f175fcbb31d3850ba4e17ce9e99a03674d2a`
  - `LuxuryEngine-0.2.0-rc1-windows-x64-symbols.zip` (`42 127 923` B): `f50c47e72c45f85b6114dcf389dc5bf878cd3d8f683487171c056c15fc912331`
  - `build-manifest.json` (`2 014` B): `e6d9db64d54e6ebdb23a035b6ab957862cf55c004f7892e3ee7c71a9b5828954`
  - `RELEASE_NOTES.md` ([RELEASE_NOTES_0.2.0-rc1.md](RELEASE_NOTES_0.2.0-rc1.md) неизменён): `238ba5668894243e3e2642fab50c172f87d1dfc1992a92469861cc315bbdd728`
- **Локальная матрица на скачанных CI-байтах (путь с пробелами и кириллицей `Luxury Релиз 0.2.0-rc1`):**
  - `test-archive.ps1` (Headless `17/17` + 3 отказа на подмену/удаление): **PASS**;
  - `test-package.ps1`: **Vulkan `22/22`** (`VULKAN_CORE_CASES=6`, `editor-native-smoke` `frames=8`), **DX12 `22/22`** (`DX12_CORE_CASES=6`, `editor-native-smoke` `frames=8`);
  - `luxury-editor --headless-check` (`quiet-bay-copy`): **PASS** (`edit=true undo=true dirty=false`); `luxury-server --smoke-ticks 10 --bind 127.0.0.1:0`: **PASS**;
  - `quiet-bay-beacon`: `--validate-project`, `--simulate-story`, `--smoke` (**Vk & DX12**, `frames=8`), **`--hot-reload --smoke`** (**Vk & DX12**, `debounce_ms=250`, `frames=8`): **все PASS**;
  - `character-gym`: `--validate-project`, `--smoke` (**Vk & DX12**, `frames=8`): **все PASS**.
- **Диск и чистота:** `target/` **`8.552 GiB` → `3.797 GiB`** (`cargo clean --profile dev`) → **`7.195 GiB`** (`7 725 443 058` B) после `verify` (`0.2.0`), `dist/` = **`913.61 MiB`** (`957 992 970` B), `CAPTURES_EXISTS=False`, `LINGERING_PIDS=0`.

## Live Hot-Reload (`WGSL` + `glTF/PNG` + сцена) с откатом Last-Known-Good (`1.1`, 2026-12-25)

- **Разгрузка `target/` и закрытие пробела `wgpu 30.0.2`:**
  - `cargo clean --profile dev` (release-кэш сохранён): `target/` **`8.113 GiB`** (`8 711 608 548` B) → **`3.797 GiB`** (`4 077 306 880` B) → `5.282 GiB` после `scene3d_mesh_playable_gpu` → `8.114 GiB` после `verify` → **`8.552 GiB`** (`9 182 816 359` B) после полной GPU-матрицы (`CAPTURES_EXISTS=False`, `LINGERING_PIDS=0`).
  - **`scene3d_mesh_playable_gpu` (`wgpu 30.0.2`):** **PASS** — **Vulkan `10/10`** (`35.33s`), **DX12 `10/10`** (`41.83s`).
- **Архитектура Live Hot-Reload (ноль новых зависимостей, `Cargo.lock` не изменён, `PROD_FORBIDDEN_HITS=0`, `PII_HITS=0`):**
  - `crates/luxury-scene/src/hot_reload.rs` (`602` total / `546` code): `AssetWatchSet` (`cap_std`, `DEFAULT_DEBOUNCE = 250 ms`, игнор `.bak`/`.tmp`/`.luxury/`, отказ `..`/symlinks/reparse, тихий retry на `os error 32/33` и пустых частичных записях) + `ProjectHotReloader`.
  - `crates/luxury-scene/src/gateway/mod.rs`: `replace_model_asset`, `check_external_scene_conflict` (`NoChange`/`ApplySafe`/`ConflictDirty`/`ConflictPlayActive`), `reload_scene_from_disk` (отказ при `play_active`).
  - `crates/luxury-render/src/cache/hot_reload.rs` (`441` total / `414` code): `ReloadableShader::{Mesh, MeshBindless, Post}`, `ShaderReloadError`, `device.push_error_scope(ErrorFilter::Validation)` + `std::task::Waker::noop()`, `invalidate_cached_assets` (без раздувания `init.rs`/`resources.rs`).
  - `crates/luxury-runtime/src/{scene3d_meshes/cache.rs, play3d.rs}`: `ModelRenderCache::invalidate_asset` и `PlaySession3D::invalidate_model_asset`.
  - `apps/editor/src/hot_reload.rs` (`217` total / `197` code) + `ui/{mod,toolbar}.rs`: авто-опрос `250 ms`, Console `Info`/`Error`, кнопка `Reload`, баннер конфликта `Reload`/`Keep` при `dirty` или `play_active`.
  - `apps/player/src/hot_reload.rs` (`86` total / `76` code) + `--hot-reload` (выключен по умолчанию, `Arc::get_mut` с `pending_models`).
- **Тесты и полная верификация:**
  - `luxury-scene --test hot_reload`: **`3/3 PASS`** (`0.02s` — валидный glTF, битые glTF/JSON/`NaN`/PNG, пустая запись, symlink-escape, `dirty` и `play_active` защита).
  - `luxury-render --test shader_hot_reload_gpu`: **PASS** — **Vulkan `1/1`** (`1.29s`), **DX12 `1/1`** (`1.67s`, попиксельно идентичный LKG-откат при сломанном WGSL + визуальное изменение при валидном).
  - `./tools/build.ps1 -Action verify` (12 крейтов, `fmt --check`, `clippy -D warnings`, `cargo test --workspace`, `luxury-headless`): **PASS**.
  - GPU-матрица **Vulkan & DX12**: `luxury-render --lib` (`12/12` Vk `12.54s` / DX12 `14.56s`), `luxury-editor --bin` (`4/4` Vk `2.71s` / DX12 `6.31s`), `openworld_gpu` (`0.43s`/`1.81s`), `quiet_bay_gpu` (`0.92s`/`2.57s`), `character_gym_gpu` (`2.43s`/`3.95s`) — **все PASS**.

## Пост-`wgpu 30.0.2` регрессия и официальная 3D-демка `first_fps_slice` (`1.1`, 2026-12-25)

- **Очистка кэша (`cargo clean --profile dev`, с сохранением release-кэша):** `target/` `8.437 GiB` (`9 059 079 258` B) → `3.797 GiB` (`4 077 306 880` B) → `5.733 GiB` после `run-3d-suite` → **`8.113 GiB`** (`8 711 608 548` B) после полного `verify`.
- **`run-3d-suite.ps1 -Backend both -NoVideo` на `wgpu 30.0.2`:** **PASS 100%** (CPU: `21`, `44`, `2`, `2`; `polygon3d`: `10/10` Vk `25.18s` и `10/10` DX12 `45.61s`; `suite3d_gpu`: `12/12` Vk `11.14s` и `12/12` DX12 `31.28s`; `captures/` удалён).
- **Dry-run динамического подсчёта крейтов из [release-rc.ps1](../../tools/release-rc.ps1):** `direct_external_crates=20`, `total_external_crates_win=219` (совпадает с [THIRD_PARTY_NOTICES.md](../architecture/THIRD_PARTY_NOTICES.md)).
- **`apps/player/examples/first_fps_slice` (официальная 3D-демка `1.1`, без новых Cargo-крейтов):**
  - Модульное расщепление монолитного `arena.rs` (`931` строка): `arena.rs` (`906` total / `842` code), `enemies.rs` (`593`/`548`), `props.rs` (`386`/`366`), `main.rs` (`314`/`292`), `tests.rs` (`271`/`242`), `sfx.rs` (`137`/`119`), `waves.rs` (`124`/`104`); `PROD_FORBIDDEN_HITS=0`, `PII_HITS=0`.
  - Враги с риггингом `humanoid.gltf` (переиспользован из `games/character-gym/assets/`, instanced `BoneMat3x4` SSBO) + 4-тайловый `ChunkedNavMesh` + `find_path` + `step_crowd_orca` + FSM (`Chase`/`Attack`/`HitReact`/`Dead`) + body/headshot hitboxes + despawn трупов.
  - Спавнер `3` волн (`3 → 4 → 5` врагов, `2.0 s` breather, респавн аптечки, `Victory` / `GameOver` / `3× restart`).
  - `6` процедурных mono 16-bit PCM `.wav` (`shot.wav` `8 422` B, `hit.wav` `4 012` B, `footstep.wav` `3 792` B, `death.wav` `15 920` B, `heal.wav` `11 510` B, `wave.wav` `21 212` B) через `kira` с `--no-audio` fallback.
  - Водонепроницаемые укрытия Sculta (`barricade.gltf` `2 010` B + `.bin` `42 768` B; `pillar.gltf` `1 991` B + `.bin` `25 488` B; `WT=ok NM=0 B=0 g=0`), текстурированный пол, 4-каскадные CSM-тени, правый muzzle flash, отдача/шейк, 100% ASCII HUD и скриншот [first-fps-slice-960x540.png](../media/first-fps-slice-960x540.png) (`273 027` B / `266.6 KiB`), встроенный в `README.md` и `README.ru.md`.
- **Проверки:** `cargo fmt --all -- --check`, `clippy --workspace --all-targets -D warnings`, `cargo test --workspace`, `luxury-headless` (`./tools/build.ps1 -Action verify`) **PASS**; `full_fps_loop_navmesh_waves_death_sfx_and_3x_restart` **PASS** (`0.67s`); `fps_slice_renders_arena_and_hud_offscreen` **PASS** (Vk `0.90s`, DX12 `3.03s`); native `--smoke --no-audio` `frames=12 wave=1 enemies=3 shots=1` **PASS** (Vk & DX12, `LINGERING_PIDS=0`); `check-docs.ps1` **PASS** (`26` MD, `984` links, `7` JSON).

## Миграция `1.1` — `wgpu 29.0.4 → 30.0.2` + `egui 0.35 → 0.38.1` + `skrifa 0.42.1 → 0.49.0` (`ADR-026`, 2026-12-23)

- **Версии (`0` дубликатов `wgpu`, `naga`, `egui`, `epaint`, `winit`, `font-types`, `read-fonts`, `skrifa` в `Cargo.lock`):**
  - `wgpu`: `29.0.4 → 30.0.2` (`naga 30.0.2`, `wgpu-core/hal/types 30.0.2`)
  - `egui`, `egui-wgpu`, `egui-winit`, `epaint_default_fonts`: `0.35.0 → 0.38.1`
  - `skrifa`: `0.42.1 → 0.49.0` *(выровнен под `epaint 0.38.1`, который требует `skrifa ^0.49.0` и `read-fonts ^0.46.0`, чтобы избежать дублирования версий в `Cargo.lock`)*
  - `winit`: `0.30.13` (без изменений, точное совпадение с `egui-wgpu`/`egui-winit 0.38.1`).
  - [THIRD_PARTY_NOTICES.md](../architecture/THIRD_PARTY_NOTICES.md): `20` прямых / **`219`** внешних крейтов Windows (`luxury-player`: `186`, `luxury-editor`: `210`, `0` без лицензии, `0` non-`crates.io`, `0` GPL-only/AGPL-only).
- **Исправленные API/runtime изменения (минимальный дифф, `unsafe_code = "forbid"`):**
  - `crates/luxury-render`: `VertexState::buffers` (`&[Option<VertexBufferLayout>]`), fallible `BufferSlice::get_mapped_range()` (без `unwrap`/`expect` в production), `Queue::present(frame)`, директива `enable wgpu_binding_array;` в `mesh_bindless.wgsl` (`naga 30.0.2`).
  - `apps/editor`: `textures.set` `SmallVec<[ImageDelta; 1]>`, обязательный `TexturesDelta::clear()` (`EguiOverlayRenderer::paint_to_view`, `Drop` для `EguiOverlayRenderer` и `EditorApp`, сохранение `frame_textures` при пропуске `paint_overlay`, `--headless-check`, `ui_frame` в тестах), `Visuals::code.bg_color`, `Id::unique`, `Event::ModifiersChanged` вместо удалённого `RawInput::modifiers` в тестах.
  - **Визуальный аудит `egui 0.38.1` (4 PNG: `1280×720` @ `100%/125%/150%`, `1920×1080`):** выявлены tofu-глифы `[]` на кнопках `↺` (регрессия `epaint_default_fonts 0.38.1`) и `Upgrade → v11`; заменены на чёткий ASCII `Reset` и `->`. Повторный скриншот `1280×720` подтвердил отсутствие `[]` и корректную вёрстку; временные PNG удалены.
- **Перф и VRAM `wgpu 29.0.4 → 30.0.2` (`stress_bench --release`, `RTX 3060`, фон `38% 18.2W` до / `42% 18.7W` после, `3–4%` по завершении):**
  - **`VRAM` (`rt_mib`):** полностью идентичен на всех 6 тирах (`154.22 / 261.16 / 838.60 / 154.22 / 145.01 / 154.22 MiB`).
  - **Vulkan `total_frame_ms`:** `tier3_5k_720p` `1.375 → 1.271 ms` (`-7.6%`), `tier3_5k_1080p` `2.256 → 2.356 ms` (`+4.4%`), `res_4k_4x` `5.884 → 6.443 ms` (`+9.5%`), `mat_1024` `1.763 → 1.700 ms` (`-3.6%`), `skin_500` `1.785 → 1.684 ms` (`-5.7%`), `highpoly_10m` `7.894 → 8.082 ms` (`+2.4%`), `overload_cliffs` **`8/8 PASS`**.
  - **DX12 `total_frame_ms`:** `tier3_5k_720p` `1.619 → 1.726 ms` (`+6.6%`), `tier3_5k_1080p` `2.668 → 2.812 ms` (`+5.4%`), `res_4k_4x` `7.883 → 8.274 ms` (`+5.0%`, `SceneMain 5.811 → 5.783`), `mat_1024` `2.438 → 2.377 ms` (`-2.5%`), `skin_500` `2.195 → 2.343 ms` (`+6.7%`), `highpoly_10m` `11.584 → 12.799 ms` (`+10.5%`, **`SceneMain 6.061 → 5.843 ms` `-3.6%`**, разница в `ShadowC2/C3` от фоновой нагрузки), `overload_cliffs` **`8/8 PASS`**.
- **Проверки:** `./tools/build.ps1 -Action verify` (12 крейтов, `fmt --check`, `clippy -D warnings`, `headless`) **PASS** (`target/` = `7.179 GiB` после `verify`, **`8.437 GiB`** после release-сборки `stress_bench` и GPU-сьютов); GPU-матрица **Vulkan & DX12**: `luxury-render --lib` **`12/12`** (Vk перепроверен после `enable wgpu_binding_array;` + `44/44` unit), `ssao_diff_gpu` (бит-в-бит: `0.0330/52.81/0.8324` Vk, `0.0333/52.73/0.8218` DX12), `luxury-editor --bin` **`4/4`** + `27/27` unit + `mcp_write_stdio` **`1/1`** + `--headless-check` + native `--smoke frames=8` (Vk & DX12), `openworld_gpu`, `character_gym_gpu`, `quiet_bay_gpu`, `first_fps_slice` (GPU + native `--smoke frames=12` Vk & DX12) — **все PASS**.

## Цикл `1.1` — гигиена релизов, аудит `egui`/`skrifa` и доводка `half_res_ssao` (2026-12-23, база `e90229f` / `v0.1.0`)

- **Гигиена релизов и GitHub:**
  - [release-rc.ps1](../../tools/release-rc.ps1): хардкод `direct_external_crates = 20` / `total_external_crates_win = 205` заменён на динамический подсчёт через `cargo metadata --offline --locked --filter-platform x86_64-pc-windows-msvc --format-version 1` (`20` / `206`, PS 5.1 AST OK).
  - Созданы недостающие GitHub-метки `dependencies` (`#0366d6`) и `rust` (`#dea584`).
- **Аудит совместимости Dependabot PR `#2–#5` (без форсирования несовместимых major-обновлений):**
  - `PR #4` (`egui-wgpu 0.35.0 → 0.38.1`) требует **`wgpu 30.0.2`** (несовместимо с закреплённым `wgpu = "=29.0.4"`).
  - `PR #3` (`skrifa 0.42.1 → 0.50.0`) дублирует стек шрифтов (`font-types 0.12.7` / `read-fonts 0.47.0` / `skrifa 0.50.0` рядом с `0.11.3` / `0.39.2` / `0.42.1` для `epaint 0.35.0`).
  - `PR #2/#3/#4/#5` отложены единым пакетом в будущую миграцию `wgpu 30 + egui 0.38 + skrifa 0.50` (комментарии опубликованы в PR `#3` и `#4`; `Cargo.toml` / `Cargo.lock` не менялись).
- **Доводка `half_res_ssao` ([ssao_upsample.wgsl](../../crates/luxury-render/src/ssao_upsample.wgsl), [ssao_diff_gpu.rs](../../crates/luxury-render/tests/ssao_diff_gpu.rs)):**
  - Добавлены точный fast-path переиспользования `(2p+1, 2p+1)` (`0` ошибок для 25% пикселей) + fallback на `eval_full_res_ssao` по аффинному лапласиану обратной глубины (`rel_lap > 0.015`, силуэты/складки) и разбросу AO (`ao_max - ao_min > 0.14`).
  - **Точность Before → After (`ssao_diff_gpu`, `1280×720`):**
    - **Vulkan:** `mae 0.1873 →` **`0.0330`**, `non_edge_mae 0.0844 →` **`0.0151`**, `bias +0.0082 →` **`-0.0037`**, `psnr_db 44.32 →` **`52.81 dB`**, `max_diff 57 →` **`35`**, `edge_mae 5.0811 →` **`0.8324`** (`-83.6%`).
    - **DX12:** `mae 0.1876 →` **`0.0333`**, `non_edge_mae 0.0837 →` **`0.0156`**, `bias +0.0089 →` **`-0.0046`**, `psnr_db 44.31 →` **`52.73 dB`**, `max_diff 58 →` **`31`**, `edge_mae 5.1303 →` **`0.8218`** (`-84.0%`).
  - **Замер `4K` (`stress_bench --release`, `RTX 3060`, Vulkan `res_4k_4x` vs `res_4k_4x_half_ssao`):**
    - Без refinement (baseline): `SSAO 1.250 → 0.283 + 0.265 = 0.548 ms` (**`-56.2%`**, `total_frame_ms 7.236 → 5.919 ms`), но `edge_mae = 5.08 > 3.0`.
    - Чисто геометрический порог (`rel_lap > 0.015`): `edge_mae = 3.81 / 3.87`, `SSAO 0.413 + 0.500 = 0.913 ms` (`-25.3%`).
    - С AO-spread + `rel_lap > 0.008`: `edge_mae = 0.12 / 0.11`, `psnr_db = 58.42 / 58.32 dB`, `SSAO 0.315 + 0.639 = 0.954 ms` (`-22.0%`).
    - Итоговый вариант (`(2p+1)` reuse + `rel_lap > 0.015` + `ao_spread > 0.14`): `edge_mae = 0.83 / 0.82`, `psnr_db = 52.81 / 52.73 dB`, `total_frame_ms 6.906 →` **`6.449 ms`** (`144.8 → 155.1 FPS`, `SSAO 0.474 + SSAOUpsample 0.622 = 1.096 ms` vs `1.148 ms` full-res, `-4.5%` / `-21%` при базовом `SSAO 0.283`).
  - **Решение по флагу:** `half_res_ssao` **остаётся opt-in (`false` по умолчанию)** — условие `edge_mae <= 3.0` и `psnr >= 42 dB` с запасом выполнено (`0.83` / `52.8 dB`), но `>= 40%` ускорения SSAO на 5 000-боксовой `4K`-сцене `res_4k_4x` не достигнуто из-за высокой плотности рёбер и warp divergence. Пороги в `ssao_diff_gpu.rs` ужесточены (`mae < 0.08`, `psnr > 50.0`, `edge_mae < 1.5`).
- **Проверки:** `./tools/build.ps1 -Action verify` (12 крейтов, `fmt --check`, `clippy -D warnings`, `headless`) **PASS** (`target/` = `7.660 GiB`); `luxury-render --lib` **`12/12`** (Vk `12.47s`, DX12 `15.28s`), `ssao_diff_gpu` (Vk `0.50s`, DX12 `1.26s`), `luxury-editor --bin luxury-editor` **`4/4`** (Vk `3.61s`, DX12 `6.86s`), `openworld_gpu` (Vk `0.68s`, DX12 `1.85s`), `character_gym_gpu` (Vk `2.46s`, DX12 `3.44s`), `quiet_bay_gpu` (Vk `1.06s`, DX12 `2.43s`), `mcp_write_stdio` **`1/1`** (`2.10s`) — **все PASS**.

## Опубликован GA-релиз `v0.1.0` (2026-12-23, `source_vcs = 12c70a15457d1c2d1b1820b2df12a92520cb2fd4`)

- **Финальный релиз (unsigned Windows x64 GA, `isDraft=false`, `isPrerelease=false`):** https://github.com/GofMan5/LuxuryEngine/releases/tag/v0.1.0 (`GO`; ручной плейтест, живое аудио, ввод, Windows Narrator и чистая внешняя Windows x64 машина — `PASS`).
- **GitHub Actions:** `release.yml` run **`51285917224`** (**PASS**, `12m12s`), `ci.yml` run **`51285460064`** (**PASS**, `2m10s`), `audit.yml` run **`51134162990`** (**PASS**, `13s`, строгий `cargo audit --deny warnings` без исключений).
- **SHA-256 опубликованных ассетов (`4/4` OK, `FORBIDDEN=0`, `18` записей в user zip):**
  - `LuxuryEngine-0.1.0-windows-x64.zip` (`14 731 569` B, `14.05 MiB`): `8d98e3b29e3815838a528a27b65db320d1ac1e9cae2ee7748dd6bcce4f7b65ad`
  - `LuxuryEngine-0.1.0-windows-x64-symbols.zip` (`39 579 834` B, `37.75 MiB`): `82c8d8f19424ac58c77a3b98f68a48961d8f67012baa352c587b892caf8cdaff`
  - `build-manifest.json` (`2 002` B): `0b3a023a36c0f1ec7df9498facc5ea555e318d2221ac0b54ce109e927759a64d`
  - `RELEASE_NOTES.md` ([RELEASE_NOTES_0.1.0.md](RELEASE_NOTES_0.1.0.md) неизменён): `f63672431f3f86bfc3f21e10e582dc82826ed73050cb0fd8bd48813f09d68f2f`
- **Локальная матрица на скачанных CI-байтах:** `test-archive.ps1` (Vulkan + tamper refusals) **PASS**; `test-package.ps1` (пробелы+кириллица, NTFS ACL RO, `editor-native-smoke`, `server` loopback) — **Headless `17/17`, Vulkan `22/22`, DX12 `22/22` PASS**; `editor --headless-check` **PASS**; `server --smoke-ticks 10` **PASS**; `quiet-bay-beacon` (`--validate-project`, `--simulate-story`, `--smoke` **Vk & DX12**) **PASS**; `character-gym` (`--validate-project`, `--smoke` **Vk & DX12**) **PASS**.
- **Прочее:** на `v0.1.0-rc4` добавлена заметка `[!NOTE]` `Superseded by v0.1.0`; `target/` = **`7.656 GiB`**, `dist/` = **`859.21 MiB`** (`LuxuryEngine-0.1.0-windows-x64` = `51.80 MiB`). Косметическая заметка на `1.1`: в `tools/release-rc.ps1:124` осталось константное `total_external_crates_win = 205` (факт после PR #6 — `206`).

## Предрелизная синхронизация перед `v0.1.0` (2026-12-22: `v0.1.0-rc4` опубликован + PR #6 слит)

- **Опубликован unsigned prerelease `v0.1.0-rc4` (`source_vcs = 030726874522fd52af01147893dadbf2b9522cb3`):**
  - **GitHub Actions:** `release.yml` run **`51128375433`** (**PASS**, `12m36s`, после фикса `0307268` с `cargo fetch --locked --target x86_64-pc-windows-msvc`), `ci.yml` runs **`51127456838`** (`2m23s`) и **`51128364456`** (`3m30s`).
  - **SHA-256 опубликованных ассетов (`4/4` OK, `FORBIDDEN=0`, `18` записей в user zip):**
    - `LuxuryEngine-0.1.0-rc4-windows-x64.zip` (`14 571 313` B): `2007a2ada96317c1a8ef43ede38e47fdcf1b8f8fd20cd78fc7318904395dc41f`
    - `LuxuryEngine-0.1.0-rc4-windows-x64-symbols.zip` (`38 960 918` B): `5c18fe67650b746c1877c728af774c61e761b0d362d6409e098e5ad94ba96f29`
    - `build-manifest.json` (`2 014` B): `68beb6e10ffa7c0d75ef77215fedf619706c6b17e68eda6aea43e8451f51a791`
    - `RELEASE_NOTES.md` (`RELEASE_NOTES_0.1.0-rc4.md` неизменён): `c342e593c6940e99e49a7d12178e77aea4d706eb7c3e7ddb82ce875a14083538`
  - **Локальная матрица на скачанных с CI байтах:** `test-archive.ps1` (Vulkan + tamper refusals) **PASS**; `test-package.ps1` (пробелы+кириллица, NTFS ACL RO, `editor-native-smoke`, `server` loopback) — **Headless `17/17`, Vulkan `22/22`, DX12 `22/22` PASS**; `editor --headless-check` **PASS**; `server --smoke-ticks 10` **PASS**; `quiet-bay-beacon` (`--validate-project`, `--simulate-story`, `--smoke` **Vk & DX12**) **PASS**; `character-gym` (`--validate-project`, `--smoke` **Vk & DX12**) **PASS**.
  - **Описание `v0.1.0-rc3`:** добавлена заметка `[!NOTE]` `Superseded by v0.1.0-rc4` (ассеты не менялись).
- **Триаж Dependabot PR перед `v0.1.0`:**
  - **PR #6 (`5beed7a`, MERGED):** `hecs 0.11.2→0.11.4`, `rmcp 3.11.0→3.16.0` (удалил `chrono 0.4.45` / `iana-time-zone`, заменил на `jiff 1.1.1`), `sha2 0.11.1→0.11.3`, `tokio 1.54.1→1.54.2`, `uuid 1.23.1→1.29.3`. Снято последнее исключение `--ignore RUSTSEC-2026-0543` в [audit.yml](../../.github/workflows/audit.yml) (`cargo audit --deny warnings` без исключений); [THIRD_PARTY_NOTICES.md](../architecture/THIRD_PARTY_NOTICES.md) обновлён (`206` внешних крейтов, `0` без лицензии, `0` non-`crates.io`).
  - **PR #2 (`epaint_default_fonts 0.35→0.38.1`), #3 (`skrifa 0.42.1→0.50.0`), #4 (`egui-wgpu 0.35→0.38.1`), #5 (`egui-winit 0.35→0.38.1`):** отложены до `1.1` (`0.x` breaking / единый пакет `egui`; #4/#5 к тому же failing CI).
- **Тег `v0.1.0` не создавался** — ожидает ручного плейтеста по [PLAYTEST_CHECKLIST_1.0.md](PLAYTEST_CHECKLIST_1.0.md) и внешних гейтов.
- **Технический pre-GA прогон `main` после PR #6 (`c490348`, 2026-12-23):**
  - `luxury-editor --test mcp_write_stdio -- --ignored --test-threads=1` (`rmcp 3.16.0`): **`1/1` PASS** (`3.00s`).
  - `luxury-render --lib -- --ignored --test-threads=1`: **Vulkan `12/12` (`12.77s`) & DX12 `12/12` (`21.32s`) PASS**.
  - `ssao_diff_gpu`: **Vulkan (`1.13s`) & DX12 (`4.21s`) PASS**; `openworld_gpu`: **Vulkan (`1.02s`) & DX12 (`1.78s`) PASS**; `character_gym_gpu`: **Vulkan (`2.98s`) & DX12 (`3.99s`) PASS**; `quiet_bay_gpu`: **Vulkan (`1.63s`) & DX12 (`2.78s`) PASS**.
  - `CAPTURES_EXISTS=False`, `LINGERING_ENGINE_PIDS=0`, `target/` = **`7.656 GiB`** (`8 220 566 555` B).
  - Подготовлен черновик [RELEASE_NOTES_0.1.0.md](RELEASE_NOTES_0.1.0.md); проверена совместимость `release.yml` и `release-rc.ps1` с финальным label `0.1.0` (regex и все пути без `-rc` работают корректно, создаётся `--draft --prerelease` до ручной публикации). В Dependabot PR `#2/#3/#4/#5` оставлены комментарии о переносе на `1.1` (PR оставлены открытыми).

## Подготовка `v0.1.0-rc4` (2026-12-22, база `a95f2d2`)

- Созданы [RELEASE_NOTES_0.1.0-rc4.md](RELEASE_NOTES_0.1.0-rc4.md), обновлены `CHANGELOG.md`, `README.md`, `README.ru.md` и `ROADMAP.md` (бейдж/ссылка `0.1.0-rc4`). `Cargo.toml` и `Cargo.lock` без изменений с `85d2bc7` (зелёный `audit.yml`).
- Разгрузка кэша перед сборкой: `cargo clean --profile dev` (`target/`: **`8.279 GiB → 3.572 GiB`**, `-4.707 GiB`, `5 703` файла, `release`-кэш сохранён, свободно на `D:` `13.68 GiB`).

## Текущий срез 3D-движка (2026-12-22, `character-gym` + `quiet-bay-beacon` в `main`)

- **Атомарная публикация обоих пакетов (`f0fcc57`, `b18b2d7`) + чистый `git status`:**
  - **`f0fcc57` — `character-gym` (AAA Character Stack + Test Gym):** `crates/luxury-runtime/src/{anim/{mod,character_rig,foot_ik,locomotion,root_motion}.rs, world3d/{mod,ragdoll}.rs, play3d.rs, lib.rs}`, `crates/luxury-runtime/tests/character_stack.rs`, `crates/luxury-scene/src/lib.rs`, `apps/player/src/gym.rs`, `apps/player/tests/character_gym_gpu.rs`, `games/character-gym/` (`56` файлов, `1.10 MiB`, `0` >512 KiB, `0` PII/URI issues). Unit: `character_stack` **`4/4`**, `anim` **`4/4`**, `ragdoll` **`1/1`**; GPU `character_gym_gpu`: **Vulkan `5.03s` & DX12 `4.28s` PASS**; `--validate-project` `schema=11 assets=20`.
  - **`b18b2d7` — `quiet-bay-beacon` + MSAA Terrain depth pass + модульный `story/*`:** `apps/player/src/story.rs` (`959` строк) расщеплён на `apps/player/src/story/{mod,schema,hud,runtime,tests}.rs` (каждый файл сильно `< 500` prod); добавлен постоянный тест `apps/player/tests/quiet_bay_gpu.rs`; `.gitignore` дополнен `**/.luxury/` (cooked cache `2.31 MiB` исключён из Git). Включены `crates/luxury-render/src/{terrain.rs, cache/{encode,prepass_encode}.rs}`, `apps/player/src/{cli,hud,app,app_3d,lib,main}.rs`, `games/quiet-bay-beacon/`. Unit: `luxury-player --lib` **`23/23`**; `--validate-project` `schema=11 assets=19`; `--cook-cache` `17/17 up_to_date`; `--simulate-story` `cells=3/3 locked_refused=1 dup_guarded=1 won_meshes=246 terrain=true water=true restart_clean=true`; GPU `quiet_bay_gpu`: **Vulkan `2.59s` (`color_buckets=775`) & DX12 `5.47s` (`color_buckets=901`) PASS**; native `--smoke` (`8` frames + resize `800×450`): **Vulkan & DX12 PASS**.
  - **Витрина `docs/media/`:** добавлены сжатые PNG [quiet-bay-beacon-960x540.png](../media/quiet-bay-beacon-960x540.png) (`231.8 KiB`) и [character-gym-960x540.png](../media/character-gym-960x540.png) (`284.5 KiB`), встроены в `README.md` и `README.ru.md` с секцией Playable Demos.
  - **Финальная проверка:** `./tools/check-docs.ps1` (`24` md, `953` links, `7` json) — **PASS**; `./tools/build.ps1 -Action verify` (все `12` крейтов, `fmt --check`, `clippy -D warnings`, `luxury-headless`) — **PASS**; `luxury-render --lib -- --ignored --test-threads=1` — **Vulkan `12/12` (`12.89s`) & DX12 `12/12` (`14.36s`) PASS**; `openworld_gpu` — **Vulkan `0.60s` & DX12 `1.38s` PASS** (`target/` = **`8.279 GiB`**, `8 889 707 480` B).

## Текущий срез 3D-движка (2026-12-22, `SoundEventQueue3D → Audio` + First Playable FPS Slice)

- **`apps/player` — Провод `SoundEventQueue3D → Audio::play_at_3d` и изолированный FPS vertical slice (`first_fps_slice`, 2026-12-22):**
  - **`apps/player/src/audio.rs`:** добавлен helper `drain_session_sound_events<B: Backend>(session, audio: Option<&mut AudioEngine<B>>, listener, scratch: &mut Vec<SoundEvent3D>) -> usize` с переиспользуемым `scratch` (0 steady-state аллокаций), безопасным no-op при `--no-audio` и предупреждениями в `stderr` для `Uuid::nil()` / ошибок; подключён в `app_3d.rs` после `sync_emitters_3d_occluded` (`NativePlay3D.sound_scratch`). Тест `audio::tests::drain_session_sound_events_plays_and_handles_no_audio_and_nil_asset` — **PASS**.
  - **`apps/player/examples/first_fps_slice/{arena,main}.rs` (без правок `Cargo.toml`/`Cargo.lock` и без новых крейтов; `examples/game_sdk_template` нетронут):** закрытая арена `24×24 m` с сеткой, стенами, укрытиями, 6 динамическими целями, патрулирующим hazard-кубом и аптечкой поверх **всех** новых API SDK (`Prefab3D`/`spawn_prefab`/`despawn_entity`, `raycast_masked` 0 self-hit, `ContactEdgeTracker`, `InputActionMap`, `FirstPersonCamera3D`, `CursorGrabRequest`, `ParticleBurstConfig::sparks`, `DecalRing3D`, `SoundEventQueue3D`, `HudOverlay3D`).
  - **Проверки:** `./tools/build.ps1 -Action verify` (12 крейтов, `fmt --check`, `clippy -D warnings`, `luxury-headless`) — **PASS**; `first_fps_slice` unit (`full_fps_loop_shoot_decal_burst_sound_victory_defeat_and_3x_restart`) — **PASS** (`0.65s`); `clippy --example first_fps_slice --all-targets -- -D warnings` — **PASS**; GPU offscreen `fps_slice_renders_arena_and_hud_offscreen` — **Vulkan `0.61s` & DX12 `1.14s` PASS** (`MAD = 0.0000/255`, `12 055 B` PNG, визуально проверен: небо без чёрной пустоты, все 6 мишеней в обзоре, вспышка, декаль, искры, hitmarker, прицел, HP/патроны, `TARGET 3HP`); native `--smoke` (`12` frames, `targets=6`, `shots=1`) — **Vulkan & DX12 PASS** на RTX 3060 (`target/` = **`7.923 GiB`**, `8 507 118 916` B). Чужой WIP (`gym.rs`, `story.rs`, `games/`, `anim/*`, `terrain.rs`, `prepass_encode.rs`, `encode.rs`, `ragdoll.rs`, `luxury-scene/src/lib.rs`) сохранён локально и **не** коммитится.

## Текущий срез 3D-движка (2026-12-22, 3D Game SDK Ergonomics + Game Feel + `HudOverlay3D`)

- **`luxury-runtime` — Игровой SDK для первой 3D-игры (`game_sdk`, `game_feel`, `hud_overlay`, `play_restart_soak`, 2026-12-22):**
  - **`game_sdk.rs` (`729` total / `636` prod incl. unit tests, `~450` production):** `Prefab3D` + `spawn_prefab` / `despawn_entity` (валидация `NaN`/границ/дублей ID), `raycast_masked` / `sphere_cast_masked` (переиспользуют `World3D::raycast_with_filter` / `sphere_cast`, 0 self-hit), double-buffered `ContactEdgeTracker` (`Enter`/`Stay`/`Exit` и `TriggerEnter`/`Exit`, 0 steady-state аллокаций), `InputActionMap`, `FirstPersonCamera3D` (`±89°` clamp + eye smoothing), pure-data `CursorGrabRequest::{Free, Confined, Locked}`.
  - **`game_feel.rs` (`290` / `253`), `particles3d.rs` (`316` / `292`), `anim/graph.rs` (`390` / `352`):** `ParticleBurstConfig` + `ParticleSystem3D::spawn_burst` (`muzzle_flash`/`sparks`, cap `MAX_PARTICLES = 4096`), bounded `SoundEventQueue3D` (`MAX_SOUND_EVENTS = 64`, `play_sound_at` / `drain_into`), `AnimBridge` (`set_bool`/`set_float`/`fire_trigger` с проверкой по `AnimGraph::states()`), проброшено в `PlaySession3D` (очередь очищается на `restart`). *Явная граница:* автоподключение `drain_sound_events()` → `Audio::play_at_3d` в `apps/player` оставлено вне диффа (не трогали параллельный WIP в `apps/player`).
  - **`hud_overlay.rs` (`449` / `394`) + `tests/play_restart_soak.rs` (`75` / `66`):** `HudOverlay3D` (прицел, HP/стамина, ammo, hitmarker, `world_prompt`, баннеры, валидные `OverlayQuad`), `20×` restart soak (`1/1 PASS`, `5.40s`). Порог broadphase **`1 024`** в `world3d/collision.rs` не тронут (`1k = 1.600 ms`, `2k = 1.749 ms`, `5k = 3.830 ms`, `10k = 5.648 ms`).
  - **Проверки:** `./tools/build.ps1 -Action verify` (все `12` крейтов, `fmt --check`, `clippy -D warnings`, `game_sdk_template`, `luxury-headless` smoke) — **PASS** (`target/` = **`7.554 GiB`**, `8 110 710 789` B). Чужой WIP (`anim/{locomotion,root_motion,character_rig,mod}.rs`, `world3d/{mod,ragdoll}.rs`, `apps/player/*`, `crates/luxury-render/*`, `crates/luxury-scene/src/lib.rs`, `games/`) оставлен нетронутым в рабочем дереве.

## Текущий срез 3D-движка (2026-12-22, `luxury-runtime` In-Game HUD + `PlaySession3D 20×` + Broadphase Audit)

- **`luxury-runtime` — Аудит 4 геймплейных блокеров первой 3D-игры, новый фасад `HudOverlay3D` и регресс `PlaySession3D 20×` (2026-12-22):**
  - **Выбор самого сырого блокера — In-Game HUD (отдельно от `egui`):** [hud_overlay.rs](../../crates/luxury-runtime/src/hud_overlay.rs) (подключён в [lib.rs](../../crates/luxury-runtime/src/lib.rs), `0` новых зависимостей, `0` `unsafe`, обратная совместимость `Schema 1..=11`). Предоставляет `HudOverlay3D`, `HudBannerKind`, `HudTextLabel`, `ScreenMarker3D`, `project_hud_marker` (`world_to_screen` + edge-clamp + distance cull): прицел (`crosshair`), `hitmarker`, `meter_bar` (HP/stamina), `ammo_counter`, `world_prompt` (`PRESS E`), модальные баннеры (`Paused`/`GameOver`/`Victory`), выпуск валидированных `OverlayQuad` для `luxury_render::OverlayScene`. Тесты: `hud_overlay` **`2/2` PASS** (`0.00s`).
  - **Регрессионный тест `PlaySession3D` `20×` start/stop/restart:** [play_restart_soak.rs](../../crates/luxury-runtime/tests/play_restart_soak.rs) — **`1/1` PASS** (`5.40s`), `0` паник, стабильные `bodies`/`triggers`/`meshes`/`particles=0` и `pos drift < 1e-4` на всех 20 циклах `samples/polygon3d-project`.
  - **Замер `broadphase` (`--release`, [collision.rs](../../crates/luxury-runtime/src/world3d/collision.rs#L168-L172), фактический порог `bodies.len() >= 1024` + `std::thread::scope`):**
    - `200`: `0.281 ms` (`query_aabb=0.005 ms`), `500`: `0.813 ms` (`0.004 ms`), `1 000` (`1 001` тел `< 1 024`): **`1.600 ms`** (`0.004 ms`), `2 000` (`2 001` тел `>= 1 024`): **`1.749 ms`** (`0.004 ms`), `5 000`: **`3.830 ms`** (`0.005 ms`), `10 000`: **`5.648 ms`** (`0.004 ms`).
    - Вывод: просадка на `1k` тел от `std::thread::scope` **не** подтверждена (на `1 000` динамических + 1 пол = `1 001 < 1 024` параллельный путь вообще не включается), а на `2 000` тел включение параллелизма даёт почти плоский рост `1.600 → 1.749 ms` (`+9%` за `2×` тел). Поэтому порог `1 024` **сохранён без регрессии**.
  - **Stage 1 Editor UI/UX (`167b8cd`):** запушен в `origin/main` без захвата чужого WIP (`apps/player`, `crates/luxury-render`, `crates/luxury-runtime`, `games/`); живой GitHub Actions CI run **`50939507720`** — **PASS (`1m50s`)**.
  - **Не коммичено:** `hud_overlay.rs`, `lib.rs` и `play_restart_soak.rs` оставлены в рабочем дереве (совместно с чужим активным WIP в `crates/luxury-runtime/src/{anim/*, world3d/*}`).

## Текущий срез 3D-движка (2026-12-22, Baseline AAA Character Stack + Blender Humanoid + Test Gym)

- **Baseline AAA Character Stack (`luxury-runtime` + `luxury-scene` + `luxury-player`, 0 новых зависимостей, 0 `unsafe`, без переписывания `BoneMat3x4`):**
  - Новые компактные модули в `crates/luxury-runtime/src/anim/`:
    - `root_motion.rs` (`266` строк): `RootMotionMode::{Disabled, LockXz, Full}`, `RootMotionExtractor`, loop wrap-around без телепорт-спайка, отсечение `NaN`/`Inf`, clamp шага и обнуление извлечённой локальной компоненты.
    - `locomotion.rs` (`713` строк, единая ось): `safe_slerp` (защита от antipodal flip `dot < 0` и `NaN`), `CharacterPoseBuffer` (предвыделенные плоские буферы TRS/world/FK/cursors без аллокаций в steady-state), фазово-синхронизированный `LocomotionRig` (`Idle ↔ Walk ↔ Run ↔ Sprint` + `Jump`/`Fall`/`Land` кроссфейд, Look-At с угловым лимитом).
    - `foot_ik.rs` (`455` строк): `FootIkConfig` / `FootIkState` поверх публичного zero-alloc `World3D::raycast_with_filter` (`queries.rs`, `534` строк, исключение собственной капсулы и `layer_mask`), плавный `pelvis drop`, аналитическое 2-bone решение с clamp `[min_reach, (L1+L2)*max_reach_ratio]` и pole-vector, выравнивание стопы по нормали с clamp `<= 38°`, fade-out в прыжке/спринте и `FootIkDebugFrame`.
    - `character_rig.rs` (`415` строк): фасад `CharacterLocomotionRig` (`Input → BlendSpace → RootMotion → Capsule → FK → FootIK → RagdollSync → BoneMat3x4`) + top-down проброс несимулируемых дочерних костей (`Neck`, `L/R Hand`, `L/R Toe`) в режиме ragdoll.
  - Расширения `world3d/ragdoll.rs` (`302` строки): zero-error мировые якоря `BallSocket` для боковых костей (бёдра/плечи), `RagdollLimits`, `despawn_ragdoll`, `clamp_ragdoll_velocities`, `write_bone_worlds`; `world3d/mod.rs`: `insert` учитывает `CollisionFilter::interacts`, добавлены `set_body_pose_and_velocity`/`remove_body_raw`/`character_speed`/`set_character_facing`; `play3d.rs`: `set_pose_override`, `set_extra_debug_boxes`, `step_physics_only`, скрытие placeholder-капсул ragdoll (`layer == 1 << 8`) вне `debug_bounds`. Re-export `Channel`/`ChannelValues`/`Interpolation`/`Node`/`Skin`/`TrsPath` в `luxury-scene/src/lib.rs`.
  - **Blender 5.3.1 humanoid + изолированный Test Gym (`games/character-gym/`):**
    - `tools/build_humanoid_blender.py` (`C:\Program Files (x86)\Steam\steamapps\common\Blender\blender.exe`): `humanoid.gltf` (`1.79 m`, `20` костей, `7` примитивов, `0` плохих весов, `4` клипа `Idle`/`Walk`/`Run`/`Jump` с реальным Root Motion на `Walk` `+1.8 m` / `Run` `+2.7 m`, чистый относительный URI `humanoid.bin`).
    - `tools/build_gym_scene.py`: `Schema 11`, `24` тела, `20` ассетов точных мировых размеров (`44×44 m` сетка `1 m`, лестница `15/20/25/30 cm`, рампы `15°/30°/45°/60°`, неровные камни, динамические ящики/шары SI, зона ragdoll).
    - `apps/player/src/gym.rs` (`393` строки): sidecar `character_gym.json`, живые клавиши `I` (Foot IK), `T` (Ragdoll), `G` (gizmos + bounds), `R` (полный сброс), HUD-телеметрия.
  - **Проверено:** `luxury-runtime --test character_stack --release` (`4/4 PASS`, `0.01s`, вкл. pointer/capacity invariance за 120 тиков), `luxury-runtime --lib --release` (`114/114 PASS`, `0.21s`), `luxury-player --lib --release` (`23/23 PASS`, `0.04s`), `clippy --release --offline --locked -p luxury-runtime -p luxury-player --lib --bins --tests -- -D warnings` (`0` warnings), `--validate-project games/character-gym` (`schema=11`, `entities=0`, `assets=20`), `character_gym_gpu --release -- --ignored --test-threads=1` (**Vulkan `0.79s` & DX12 `1.43s` PASS**), визуально проинспектированы все 6 PNG (`stairs IK OFF/ON` `PELVIS: -0.16M`, `ramp 30° IK OFF/ON` `PELVIS: -0.05M`, `sprint` `6.7 m/s`, `ragdoll` без отрыва кистей/носков и без белых коробок; временные PNG удалены), `./tools/check-docs.ps1` (**PASS**, `24` md, `951` links, `7` json).
  - **Перф (`--release`, Anim+RM+FK+FootIK+Palette):** `1` персонаж **`0.0096–0.0107 ms/tick`**, `20` одновременных IK-персонажей **`0.1784–0.1898 ms/tick`** (`8.92–9.49 µs/char`). `target/` = **`7.464 GiB`** (`8 014 056 417` B, `< 8 GiB` warn / `12 GiB` stop).
  - **Не тронуто:** чужой WIP в `apps/editor/*`, `crates/luxury-scene/tests/owner_lock.rs`, `CHANGELOG.md`, `games/quiet-bay-beacon/`, `dist/LuxuryEngine-0.1.0-rc1/rc2/rc3-*`, `Cargo.lock`. Не коммитилось.

## Текущий срез 3D-движка (2026-12-22, `luxury-editor` UI Redesign + `owner_lock.rs` Fix)

- **`luxury-editor` — Модернизация UI (`egui 0.35.0`) + декомпозиция `ui.rs` (`975` строк → `14` модулей) + фикс флейка `owner_lock.rs` (2026-12-22):**
  - **Фикс CI-флейка `crates/luxury-scene/tests/owner_lock.rs`:** добавлен `AtomicUsize` в `fixture()` против коллизии грубых тиков `SystemTime` на Windows (`owner_lock_50x = 50/50 PASS`).
  - **Расщепление монолита `apps/editor/src/ui.rs` (`975` строк) в `apps/editor/src/ui/` (каждый файл `<= 594` total / `<= 566` prod, `0` новых зависимостей, `0` `unsafe`, `0` `include!` / `pub use *`):**
    - `mod.rs` (`545`/`509`), `apply.rs` (`290`/`284`), `inspector.rs` (`594`/`566`), `outliner.rs` (`353`/`332`), `command_palette.rs` (`285`/`270`), `console.rs` (`279`/`254`), `layout.rs` (`249`/`220`), `tests.rs` (`242`/`216`), `toolbar.rs` (`210`/`194`), `viewport_hud.rs` (`181`/`166`), `theme.rs` (`178`/`139`), `drag_undo.rs` (`140`/`119`), `browser.rs` (`124`/`117`), `shortcuts.rs` (`72`/`61`).
  - **Функционал и эргономика:** 4-уровневая графитовая тема с единой RGB-палитрой осей (`X=#E05252`, `Y=#5CC25A`, `Z=#4C8DFF`), верхний тулбар (`Schema vN`, dirty `●`, `Undo`/`Redo`/`Save`, `Play`/`Pause`/`Step`/`Stop`, `Q/W/E/R`, `World`/`Local`, `Snap`, backend, `Ctrl+K`, переключатели панелей), Outliner с поиском/фильтрами/бейджами/`F2`-переименованием, Inspector с цветными X/Y/Z `DragValue` + Reset + **`DragUndoCoalescer`** (1 Undo-шаг на drag), нижний таб-ящик (`Content Browser` / `Console` / `Stats`), `Ctrl+K`/`Ctrl+P` Command Palette, плавающие viewport HUD-пилюли + RGB-триада, user-settings JSON-сохранение раскладки (`%APPDATA%\LuxuryEngine\editor-layout.json`, никогда не в проект/установку), навигация камеры `MMB` orbit / `Shift+MMB` pan / `RMB`+wheel speed.
  - **Проверки (финальный перепрогон после визуальных правок):** `./tools/build.ps1 -Action verify` (12 крейтов, `fmt --check`, `clippy -D warnings`, `headless`) **PASS** (`target/` = `6.928 GiB`); `owner_lock` **`50/50` PASS**; `luxury-editor` unit **`27/27` PASS** (`6` новых `ui::tests`), GPU offscreen **`4/4` PASS** (Vulkan `3.15s` и DX12 `5.68s`), `mcp_write_stdio` **`1/1` PASS** (`1.29s`), `--headless-check` **PASS**, native `--smoke` **PASS** (Vulkan & DX12 `8` frames). Обновлённые PNG (`1280×720` @ `100%/150%`, `1920×1080`) визуально подтвердили резкие HUD-пилюли (`fade_in(false)`), чистые кнопки `Out`/`Log`/`Insp` и единый заголовок `Physics (SI)`. Скриншот сохранён в [editor-1280x720.png](../media/editor-1280x720.png) (`123.6 KiB`) и встроен в `README.md` / `README.ru.md`.
  - **Заметка по чужому WIP:** `crates/luxury-render/src/cache/prepass_encode.rs:247` уже был исправлен в рабочем дереве на `&self.lighting_group_flat`; параллельные правки в `crates/luxury-render`, `crates/luxury-runtime`, `apps/player` и `games/` **не** индексировались и **не** откатывались.

## Текущий срез 3D-движка (2026-12-22, `0.1.0-rc3`: CVE Fixes + Early-Z Occluder Sort Fix)

- **`0.1.0-rc3` — Закрытие 3 CVE в `serde_json`, снятие yanked, фикс `1.5×–2.4×` early-Z регрессии в `SceneMain` и `release-rc.ps1` Git SHA (2026-12-22):**
  - **Безопасность зависимостей (`Cargo.lock` diff строго `5` пакетов, `10 insertions / 10 deletions`, `sha256: d5b1b77ff30ab6d56aa5ccf3bb1bbb18f18b5d105025ed8362ac526eabc03150`):**
    - `serde_json = "=1.0.154" → "=1.0.157"` (закрыты `RUSTSEC-2026-0650`, `RUSTSEC-2026-0659`, `RUSTSEC-2026-0649`);
    - `serde` / `serde_core` / `serde_derive = "=1.0.229" → "=1.0.230"` и `pin-project-lite 0.2.18 → 0.2.19` (сняты yanked-предупреждения);
    - [THIRD_PARTY_NOTICES.md](../architecture/THIRD_PARTY_NOTICES.md) актуализирован по `cargo metadata --offline --locked --filter-platform x86_64-pc-windows-msvc` (`20` прямых / `205` внешних крейтов);
    - [audit.yml](../../.github/workflows/audit.yml): `cargo audit --deny warnings --ignore RUSTSEC-2026-0543` (узкое исключение только для unfixable транзитивного `chrono 0.4.45` через `rmcp 3.11.0` / `schemars 1.2.3`).
  - **Корневой фикс `1.5×–2.4×` регрессии early-Z в `SceneMain`:**
    - В `cache/resources.rs` и `cache/bindless.rs` булев `is_occluder = ex * ey * ez >= 2.0 || max_dim >= 3.0` помечал все `4 964` малых кубика (`vol=7.13 m³`) наравне со стенами-окклюдерами (`9×5×0.8`, `vol=36 m³`, `max_face=45 m²`), из-за чего `geometry_id 10..13 < 900` рисовались **раньше** стен.
    - Вынесен общий 3-уровневый хелпер `passes::occluder_sort_rank` в [cache/passes.rs](../../crates/luxury-render/src/cache/passes.rs) (убрано дублирование между `resources.rs` и `bindless.rs`, добавлен unit-тест `occluder_sort_rank_orders_walls_before_small_boxes`). Добавлен флаг `--no-bindless` в `stress_bench/main.rs`.
    - **A/B замер (`RTX 3060`, `--release`, фон `34–56% / 21–30 W` → нагрузка `99% P0 1980 MHz / 98.5–99.9 W`):**
      - `tier3_5k_720p`: Vk **`2.394 → 1.603 ms`** (`Group 1: 1.557 ms`, `Main 1.654 → 0.860`), DX12 **`3.748 → 1.900 ms`** (`Group 1: 1.851 ms`, `-49%`);
      - `tier3_5k_1080p`: Vk **`4.450 → 2.316 ms`** (`-48%`), DX12 **`6.427 → 3.130 ms`** (`Group 1: 3.030 ms`, `-51%`);
      - `tier4_10k_720p`: Vk **`3.373 → 2.164 ms`** (`-36%`), DX12 **`5.683 → 2.933 ms`** (`Group 1: 2.764 ms`, `-48%`);
      - `dyn_storm_16k`: Vk **`3.205 → 2.173 ms`** (`-32%`), DX12 **`4.970 → 2.734 ms`** (`-45%`);
      - `res_4k_4x`: Vk **`13.271 → 6.632 ms`** (`Group 1: 6.509 ms`, `153.6 FPS`, `Main 10.850 → 4.206`), DX12 **`21.005 → 8.688 ms`** (`Group 1: 8.438 ms`, `118.5 FPS`, `-59%`);
      - `res_4k_4x_half_ssao`: Vk **`6.355 ms`** (`157.4 FPS`), DX12 **`8.408 ms`** (`118.9 FPS`); `highpoly_10m` Vk: **`9.589 ms`** (`104.3 FPS`); `mat_64/256/1024` Vk: `1.984 / 1.964 / 1.932 ms` (`bindless` vs `Group 1` в пределах `0.1–3%` по GPU-времени).
  - **[release-rc.ps1](../../tools/release-rc.ps1):** записывает реальный SHA коммита из `git rev-parse HEAD` в `build-manifest.json` при наличии `.git`. Подготовлены [RELEASE_NOTES_0.1.0-rc3.md](RELEASE_NOTES_0.1.0-rc3.md) и обновлён [CHANGELOG.md](../../CHANGELOG.md).
  - **Проверки:** `./tools/build.ps1 -Action verify` (12 крейтов, `fmt --check`, `clippy -D warnings`, `headless`) **PASS**; `run-3d-suite.ps1 -Backend both -NoVideo -IncludeExtraGpuSuites` **PASS**; `luxury-render --lib -- --ignored` **`12/12` PASS** (Vk `10.99s`, DX12 `13.28s`); `ssao_diff_gpu` **PASS** (Vk `0.51s`, DX12 `1.11s`); `openworld_gpu` (`-p luxury-player`) **PASS** (Vk `1.06s`, DX12 `1.77s`); `CAPTURES_EXISTS=False`, `LINGERING_ENGINE_PIDS=0`. `target/` = **`10.702 GiB`** (`11 491 089 203` B, warning `8 GiB` / stop `12 GiB`).

- **Post-`0.1.0-rc2` Hardening — Deterministic DAG Test, `check-docs` Guard, Security CI, `ssao.wgsl` Fix & Clean `[IDLE]` Matrix (2026-12-21):**
  - **DAG & Docs & Hygiene:**
    - [task_graph.rs](../../crates/luxury-core/src/task_graph.rs): `dag_runs_concurrent_readers_in_parallel_and_serializes_writer` переведён с `thread::sleep(12 ms)` на детерминированный `Condvar::wait_timeout_while` rendezvous → **`100/100`** проходов без флейков.
    - [check-docs.ps1](../../tools/check-docs.ps1): добавлен гард gitignored-ссылок через UTF-8 LF `git check-ignore --stdin` (PS 5.1 AST OK; поймал тестовую ссылку на `dist/`).
    - CI / Security: обновлены actions в [ci.yml](../../.github/workflows/ci.yml) (`actions/checkout@v7.0.1` Node 24, `dtolnay/rust-toolchain@v1`, `Swatinem/rust-cache@v2.9.3`), добавлены [audit.yml](../../.github/workflows/audit.yml) (`cargo audit --deny warnings` через `taiki-e/install-action@v2.91.5`) и [dependabot.yml](../../.github/dependabot.yml).
    - Удалены `8` проверенно пустых legacy-каталогов из `crates/` (`luxury-audio`, `luxury-ecs`, `luxury-editor`, `luxury-input`, `luxury-math`, `luxury-physics`, `luxury-scripting`, `luxury-ui`).
  - **`half_res_ssao` (найден и исправлен корневой баг в [ssao.wgsl](../../crates/luxury-render/src/ssao.wgsl)):**
    - Причина старых `mae=3.6743, bias=-1.5470, edge_mae=8.6266` — float UV→int усечение в `ssao.wgsl`, где центры half-res пикселей попадали на точные целые границы full-res `depth_texture` и из-за IEEE-754 сдвигались на 1 пиксель. Переход на точные целочисленные координаты (`floor(uv * dim + 1e-3)`) + `sigma_z = max(0.008, z * 0.003)` в [ssao_upsample.wgsl](../../crates/luxury-render/src/ssao_upsample.wgsl) дал:
      - **Vulkan:** `mae 3.6743 →` **`0.1873`** (`19.6×`), `non_edge_mae 3.5632 →` **`0.0844`**, `bias -1.5470 →` **`+0.0082`**, `psnr_db 31.88 →` **`44.32 dB`**, `max_diff 68 →` **`57`**, `edge_mae 8.6266 →` **`5.0811`** (`96.6%` exact-zero pixels).
      - **DX12:** `mae 3.6743 →` **`0.1876`**, `non_edge_mae` **`0.0837`**, `bias` **`+0.0089`**, `psnr_db` **`44.31 dB`**, `max_diff` **`58`**, `edge_mae 8.6501 →` **`5.1303`**.
    - Так как `edge_mae ~5.08 > 3.0`, `half_res_ssao` **остаётся opt-in (`false` по умолчанию)**.
  - **Чистый `[IDLE]` `stress_bench --tier all` (`nvidia-smi`: `0%` до `38.52 W / 48 °C` и после `111.08 W / 64.9 °C`, `--release`, `RTX 3060`):**
    - `mat_64 / 256 / 1024`: Vk `1.932 / 1.746 / 1.743 ms` (`cpu 1.605`), DX12 `2.456 / 2.782 / 2.697 ms` (`cpu 1.527–1.694`, `d=4 ind=4 p=5 bg=7`).
    - `skin_100 / 500 / 1000`: Vk `0.721 / 1.866 / 2.738 ms`, DX12 `0.853 / 2.256 / 2.957 ms` (`d=8 bg=10`).
    - `dyn_storm_10k / 16k`: Vk `2.933 / 3.394 ms` (`93.0%` culled on `10k`), DX12 `3.953 / 5.453 ms`.
    - `highpoly_1m / 5m / 10m`: Vk `1.459 / 4.765 / 10.344 ms` (`96.7 FPS`), DX12 `1.476 / 6.540 / 12.018 ms` (`83.2 FPS`).
    - `res_4k_4x → half_ssao`: Vk `13.519 → 11.295 ms` (`74.0 → 88.5 FPS`, **`SSAO 1.010 → 0.282+0.265 = 0.547 ms`, `-45.8%`**); DX12 `17.802 → 17.542 ms` (`SSAO 0.938 → 0.247+0.258 = 0.505 ms`, **`-46.2%`**).
    - `overdraw_1024`: Vk `3.463 ms`, DX12 `4.668 ms`. `overload_cliffs`: **`8/8 PASS`** на обоих бэкендах.
  - **Проверки:** `./tools/build.ps1 -Action verify` (12 крейтов, `fmt`, `clippy -D warnings`, `headless`) **PASS**; `run-3d-suite.ps1 -Backend both -NoVideo -IncludeExtraGpuSuites` **PASS**; `luxury-render --lib -- --ignored` **`12/12` PASS** (Vk `10.28s`, DX12 `12.43s`); `ssao_diff_gpu` **PASS**; `openworld_gpu` **PASS** (Vk `0.45s`, DX12 `1.14s`); `./tools/check-docs.ps1` **PASS** (`22` md, `926` links, `7` json); `CAPTURES_EXISTS=False`, `LINGERING_ENGINE_PIDS=0`. `target/` = **`8.797 GiB`** (`9 445 996 213` B).

- **Волна 4 — `World3D` Dense/SoA & Cached `DynamicBvh` (`10k` тел), Bindless Material Table (`mat_1024`), Cross-Bilateral `half_res_ssao` + Fix `mesh.wgsl:342`, M9 Sync & `0.1.0-rc2` (2026-12-21):**
  - **1. `world3d_tick` (`<= 10 000` тел) & `parallel_map_into` (0 новых зависимостей, 0 `unsafe`):**
    - Расщеплён `solver.rs` (`924`) → [`solver.rs`](../../crates/luxury-runtime/src/world3d/solver.rs) (`620` total / `569` prod) + [`solver_pgs.rs`](../../crates/luxury-runtime/src/world3d/solver_pgs.rs) (`421` / `397`) + [`solver_broadphase.rs`](../../crates/luxury-runtime/src/world3d/solver_broadphase.rs) (`231` / `215`).
    - Добавлен [`body_table.rs`](../../crates/luxury-runtime/src/world3d/body_table.rs) (`100` / `83` prod): `BodyTable` (плотный `Vec<(Uuid, Body3D)>` + `HashMap<Uuid, usize>`), убран `BTreeMap` copy-out/write-back из `World3D::step_world_post_character` и добавлен O(1) `get_by_index` в `queries.rs`.
    - `SpatialIndex` объединён с общим `solver_scratch.bvh` + `bvh_leaf_by_idx` (`bvh.rs`: `rebuild_from_entries_with_leaves`, `contains_leaf`, стек `[u32; 64]`, O(N) early-abort в `sync_bvh` при `>10%` escaped AABBs вместо бесполезных 5k AVL-обновлений). Добавлен `global_min_he` early-out в `run_ccd_pass` и параллельный BVH broadphase (`>= 1 024` тел).
    - `JobPool::parallel_map_into` ([jobs.rs](../../crates/luxury-core/src/jobs.rs)) ограничен `effective_grain = min_grain.max(32_768)`: **`16k`: `0.427 ms (0.40×)` → `0.177–0.185 ms (0.96–1.11×)`**, **`64k`: `0.524 ms (1.36× @ 12T)`**.
    - **`world3d_tick` (W3 → W4, `--release`, `12`T):** `200: 0.434→0.318 ms`, `500: 1.214→0.826 ms`, **`1k: 2.452→1.799 ms`**, **`2k: 4.801→1.825 ms`**, **`5k: 12.086→4.297 ms` (`2.81×` vs W3, `34.46×` vs W2 `148.09 ms`)**, **`10k: 6.641 ms`**, `query_aabb`: **`0.003–0.005 ms`**.
  - **2. Capability-Gated Bindless Material Table + `mat_1024`:**
    - Добавлены [`mesh_bindless.wgsl`](../../crates/luxury-render/src/mesh_bindless.wgsl) (`binding_array<texture_2d<f32>, 2048>` + Material SSBO, явный `textureSampleGrad`, `directional_visibility` только в `fs_shadowed`) и [`cache/bindless.rs`](../../crates/luxury-render/src/cache/bindless.rs) (`649` / `616` prod, `GpuBindlessMaterial` `64 B` `#[repr(C)]` с `size_of`/`offset_of!` ассертами, авто-fallback на `Group 1`). `gpu_cull.wgsl` пробрасывает `material_idx` через `draw_meta.w` → `out_mat_indices`; `MAX_CACHED_TEXTURES = 2048`.
    - `stress_bench` подтверждает `bindless_active=true` на **Vulkan (`max_sampled_tex=524 288`)** и **DX12 (`393 212`)**; добавлен тир `mat_1024`. **`mat_64 / mat_256 / mat_1024` все свёрнуты до `draws=4.0, indirect=4.0, pipes=5.0, bgs=7.0`!**
  - **3. Cross-Bilateral Depth-Aware Upsample для `half_res_ssao` + фикс `mesh.wgsl:342`:**
    - Добавлен [`ssao_upsample.wgsl`](../../crates/luxury-render/src/ssao_upsample.wgsl) (быстрая проективная линеаризация `1 / max(abs(cw2*d + cw3), 1e-6)` + 2×2 depth-aware веса + nearest fallback; `SSAOUpsample` на 4K ускорен `0.504→0.268 ms` Vk, `0.528→0.314 ms` DX12).
    - Найден и исправлен **pre-existing баг** в `mesh.wgsl:342` (и `mesh_bindless.wgsl:284`): `screen_uv` делился на half-res `textureDimensions(screen_ao_texture)`, отсекая 75% экрана при `half_res_ssao=true`. `ssao.wgsl:62` выровнен по `floor(in.uv * vec2<f32>(dim))`.
    - **`ssao_diff_gpu` (`1280×720`, исправленный UV):** Vulkan `mae=3.6743, psnr_db=31.88, max_diff=68, edge_mae=8.6266`; DX12 `mae=3.6743, psnr_db=31.88, max_diff=68, edge_mae=8.6501` (**PASS**). `half_res_ssao` остаётся **opt-in (`false` по умолчанию)**, так как `edge_mae ~8.63 > 3.0`.
  - **4. Полная GPU-матрица (`[BUSY GPU]`, `nvidia-smi: 78–83%, 131–143 W, 75–79 °C`) & регрессия:**
    - `overload_cliffs`: **`8/8` PASS** на Vulkan и DX12.
    - **Vulkan / DX12 (`total_frame_ms`, `[BUSY GPU]`):** `mat_64`: `2.054 / 3.203 ms`, `mat_256`: `2.027 / 2.886 ms`, `mat_1024`: `2.025 / 3.005 ms` (`d=4 ind=4 bg=7`); `skin_100`: `0.691 / 1.246 ms`, `skin_500`: `2.022 / 2.623 ms`, `skin_1000`: `3.009 / 3.834 ms` (`d=8 bg=10`); `dyn_storm_10k/16k`: `3.341/3.657 ms` Vk, `5.367/5.520 ms` DX12; `highpoly_1m/5m/10m`: `1.651/6.834/11.777 ms` Vk, `2.031/7.848/15.359 ms` DX12; `res_1440p_4x/1x`: `6.362/5.991 ms` Vk, `10.305/9.025 ms` DX12; `res_4k_4x/half_ssao/1x`: `13.930/13.214/13.275 ms` Vk (`SSAO 0.929 → 0.265+0.271=0.536 ms`), `21.698/21.395/20.291 ms` DX12 (`SSAO 0.910 → 0.231+0.291=0.522 ms`); `overdraw_1024`: `3.718 / 4.809 ms`.
    - **Регрессия:** `./tools/build.ps1 -Action verify` (12 крейтов, `fmt --check`, `clippy -D warnings`, `luxury-headless` smoke) — **PASS**; `./tools/run-3d-suite.ps1 -Backend both -NoVideo -IncludeExtraGpuSuites` — **PASS**; `luxury-render --lib -- --ignored --test-threads=1` — **`12/12` PASS** (Vk `11.97s`, DX12 `14.09s`); `ssao_diff_gpu -- --ignored` — **PASS** (Vk `0.55s`, DX12 `1.21s`); `openworld_gpu -- --ignored` — **PASS** (Vk `0.60s`, DX12 `1.38s`).
  - **5. `M9.1–M9.3` doc sync & релиз-кандидат [`0.1.0-rc2`](https://github.com/GofMan5/LuxuryEngine/releases/tag/v0.1.0-rc2) (`rc1` нетронут, `4/4` SHA-256 OK):**
    - Актуализирован [README.md](../../README.md) (`12` members, `Schema 1..=11`, `11` read-only MCP tools, Windows x64 `Vulkan > DX12`, `0.1.0-rc2`, правила bug report) и создан [RELEASE_NOTES_0.1.0-rc2.md](RELEASE_NOTES_0.1.0-rc2.md).
    - Артефакты **`dist/LuxuryEngine-0.1.0-rc2-windows-x64/`** (`50 527 022` B / `48.19 MiB`; общий `dist/` = **`742 583 385` B / `708.18 MiB`**):
      - `LuxuryEngine-0.1.0-rc2-windows-x64.zip` — **`13 785 251` B (`13.15 MiB`)**, `sha256: e909a639e1f0228e66110d4478c78e18c047a6ee52a43e8fa51eeab2f552a3fd` (`18` entries, `FORBIDDEN=0`);
      - `LuxuryEngine-0.1.0-rc2-windows-x64-symbols.zip` — **`36 730 727` B (`35.03 MiB`)**, `sha256: f0f9ee53b55ce32fce99cd4c62813028bcc0c58df768c6d4001c99c6ba2a98f1` (`3` PDBs);
      - `build-manifest.json` — **`2 812` B**, `sha256: ef227cfaf8bf949f21d856103f13ce90bce5f9a45638576985508a695357fc36` (`source_vcs: "NO_GIT"`, `cargo_lock_sha256: 93db55e31da6e792fa1f0fec141cae8f71bdae988145ae377e0cb96d1b120bdc`);
      - `RELEASE_NOTES.md` — **`7 845` B**, `sha256: c8e5e28e41795f77bf7f80d65c88fa27fff258988fad37b20cf929c42b8c8788`;
      - `SHA256SUMS.txt` — **`387` B** (`4/4` OK, `METADATA_LEAKS=0`).
    - Проверка распакованного `0.1.0-rc2` (Unicode + пробелы temp, автоочистка): [test-archive.ps1](../../tools/test-archive.ps1) (Vulkan, **`PassedCases=6`**, 3 отказа: `Hash mismatch`, `Missing checker.png`, `Missing walk.gltf`); [test-package.ps1](../../tools/test-package.ps1): **Headless `17/17` PASS** (`PassedCases=3`), **Vulkan `22/22` PASS** (`PassedCases=6`, `editor-native-smoke` `frames=8`, `17 files unchanged`), **DX12 `22/22` PASS** (`PassedCases=6`, `editor-native-smoke` `frames=8`, `17 files unchanged`). `CLEANED_UNICODE_TEMP=True`, `CAPTURES_EXISTS=False`, `LINGERING_ENGINE_PIDS=0`. `target/` = **`8.796 GiB`** (`9 445 098 669` B, warning `8 GiB` / stop `12 GiB`).
    - **Внешние гейты 1.0 (`EXTERNAL / NOT RUN`):** `cargo-audit`/CVE, подпись кода/лицензия издателя, ручная 15/30-мин интерактивная сессия + аудио + screen reader, чистая внешняя Windows-машина.

- **Волна 3 — Декомпозиция монолитов, `parallel_map`, `world3d_tick` `O(N log N)`, SSBO `BoneMat3x4` Instanced Skinning (`skin_500/1000`), `mat_256` Early-Z/Bind Dedup & `half_res_ssao` Image-Diff (2026-12-20):**
  - **1. Декомпозиция без изменения поведения (0 новых зависимостей, 0 `unsafe`, без трогания `host/mod.rs` / `editor/ui.rs` / `dist/LuxuryEngine-0.1.0-rc1-windows-x64/`):**
    - `crates/luxury-render/src/mesh.rs` (`976`) → [`mesh/mod.rs`](../../crates/luxury-render/src/mesh/mod.rs) (`404`), [`mesh/material.rs`](../../crates/luxury-render/src/mesh/material.rs) (`380`), [`mesh/lighting.rs`](../../crates/luxury-render/src/mesh/lighting.rs) (`157`), [`mesh/frustum.rs`](../../crates/luxury-render/src/mesh/frustum.rs) (`82`).
    - `crates/luxury-render/src/cache/encode.rs` (`959`) → [`cache/encode.rs`](../../crates/luxury-render/src/cache/encode.rs) (`758`, запас `242` строки) + [`cache/prepass_encode.rs`](../../crates/luxury-render/src/cache/prepass_encode.rs) (`254`, CSM + Hi-Z/GpuCull + DepthPrepass/SSAO).
    - `crates/luxury-runtime/src/world3d/solver.rs` (`1114` после правок → `924`) + [`world3d/solver_broadphase.rs`](../../crates/luxury-runtime/src/world3d/solver_broadphase.rs) (`205`).
  - **2. CPU-масштабирование (`--release`, 12 hw threads):**
    - **[jobs.rs](../../crates/luxury-core/src/jobs.rs) (`732` строк):** `parallel_map` переведён с `256`-чанкового `Mutex<Vec<...>>` + `sort` на непрерывное разбиение по полосам (`1` `Vec<R>`/полоса, `1` общий `Mutex<Vec<Option<Vec<R>>>>`); добавлены `parallel_map_arc` (без `.clone()` входа) и `parallel_map_into` (`std::thread::scope` + disjoint `chunks_mut`). **`parallel_map_alloc_16k`:** `0.40× → 1.42× @ 12T`; **`parallel_map_arc_16k`:** `0.173 → 0.064 ms` (**`2.70× @ 8T`**, `2.48× @ 12T`); **`parallel_map_arc_64k`:** `0.672 → 0.172 ms` (**`3.92× @ 12T`**); **`parallel_for_cull_64k`:** `1.738 → 0.234 ms` (**`7.42× @ 12T`**, `61.9%` eff). `parallel_map_into` (`std::thread::scope`) медленнее на микро-ядрах (`0.40× @ 12T` на `16k`, `1.58×` на `64k`) из-за стоимости spawn/join потоков на Windows.
    - **[bvh.rs](../../crates/luxury-runtime/src/world3d/bvh.rs), [collision.rs](../../crates/luxury-runtime/src/world3d/collision.rs), [solver.rs](../../crates/luxury-runtime/src/world3d/solver.rs), [solver_broadphase.rs](../../crates/luxury-runtime/src/world3d/solver_broadphase.rs), [mod.rs](../../crates/luxury-runtime/src/world3d/mod.rs):** стек `[u32; 128]` в `query_aabb`/`query_ray` (0 heap-аллокаций), `SolverScratch` (переиспользование всех per-substep `Vec` и `DynamicBvh`), устранены все 3 `O(N²)` петли (`propagate_wake_islands` + fast-exit, `run_ccd_pass` + `find_first_toi_with_bvh`, `filter_coplanar_seams_with_bvh`), `parallel_scope_map` в `solve_velocity_islands_parallel` заменён на `JobPool::global().parallel_map`, двойной `get`+`insert` в `BTreeMap` заменён на `get_mut`.
    - **`world3d_tick` (Wave 2 / Before → Wave 3):** `200` тел: `0.787 → 0.434 ms` (`-44.9%`), `500`: `2.220 → 1.214 ms` (`-45.3%`), **`1 000`: `5.895 → 2.452 ms` (`-58.4%`, `2.40×`)**, **`2 000`: `25.269 → 4.801 ms` (`-81.0%`, `5.26×`)**, **`5 000`: `148.092 → 12.086 ms` (`-91.8%`, `12.25×`)**. `query_aabb_ms`: `0.006–0.016 ms`.
  - **3. Скиннинг толпы (`SSBO BoneMat3x4` + Instanced Batching):**
    - Compact `#[repr(C)] GpuBoneMat3x4` (`48 B`, `offset_of!` asserts для `std430`, `-25%` upload/VRAM), `var<storage, read> skin_palettes: array<BoneMat3x4>` в [mesh.wgsl](../../crates/luxury-render/src/mesh.wgsl) и [shadow.wgsl](../../crates/luxury-render/src/shadow.wgsl), выделенный `skinned_instance_buffer`, `PreparedSkinnedBatch` (батчинг по `(mat_key, geometry_id)` с видимыми инстансами вначале), проверка `max_storage_buffer_binding_size`, добавлен тир **`skin_1000` (`1 000 × 64` кости, `512 000` tris)** в [vectors.rs](../../crates/luxury-render/examples/stress_bench/vectors.rs).
    - **Before (Волна 2) → After (Волна 3, `draws=8`, `bgs=10` вместо `500×6=3 000`):**
      - **`skin_100`:** Vulkan GPU `1.761 → 0.716 ms` (`568 → 1 397 FPS`, **`2.46×`**); DX12 GPU `2.119 → 1.106 ms` (`472 → 904 FPS`, **`1.92×`**).
      - **`skin_500`:** Vulkan GPU **`7.384 → 2.014 ms` (`135 → 497 FPS`, `3.67×`)**, CPU `3.570 → 1.442–2.603 ms` (`p50=1.138–1.480`, `enc=0.060 ms`), upload `2.11 → 1.59 MiB` (`-25%`); DX12 GPU **`8.157 → 2.697 ms` (`123 → 371 FPS`, `3.02×`)**, CPU `2.691 → 1.884 ms` (`p50=1.527`, `enc=0.185 ms`).
      - **`skin_1000` (новый тир, `3.18 MiB`/кадр):** Vulkan GPU **`2.873 ms` (`348 FPS`, `enc=0.077 ms`, `cpu_p50=2.421 ms`)**; DX12 GPU **`3.721 ms` (`269 FPS`, `enc=0.179 ms`, `cpu_p50=3.406 ms`)**.
  - **4. `mat_256` Early-Z/Bind Dedup & `half_res_ssao` Image-Diff:**
    - Проверена поддержка адаптера RTX 3060 (`stress_bench`): **`bindless_tex_arr=true`** (`TEXTURE_BINDING_ARRAY`), `max_storage_mib=2047` на **Vulkan и DX12**; портативный путь `Group 1` сохранён без риска для min-spec устройств.
    - В [resources.rs](../../crates/luxury-render/src/cache/resources.rs), [passes.rs](../../crates/luxury-render/src/cache/passes.rs) и [encode.rs](../../crates/luxury-render/src/cache/encode.rs) добавлена сортировка `group_order_scratch` по `(!is_occluder, geometry_id, mat_key)` (сохраняет раннее Z-отсечение за стенами-окклюдерами!) и пропуск повторных `VB0`/`IB`/`BG1` привязок. `mat_256` DX12 CPU `3.057 → 2.887 ms` (`p50=2.564`), Vulkan `2.041 → 2.005 ms` (`p50=1.907`). *(Примечание: во время финального прогона `stress_bench` на хосте присутствовала сторонняя нагрузка на GPU `nvidia-smi: utilization=72–75%, 130–131 W, 76–78 °C`, поэтому абсолютные `SceneMain` времена пиксельно-тяжёлых тиров вроде `res_4k_4x` `14.33 / 20.53 ms` и `tier3_5k_720p` `2.38 / 3.57 ms` НЕ являются чистым apples-to-apples сравнением с простоем Волны 2 — при этом `highpoly_10m` даже под этой нагрузкой ускорился `80 → 87.8 FPS` Vk и `77 → 88.8 FPS` DX12, `overload_cliffs` `8/8` PASS на обоих бэкендах.)*
    - Добавлен [ssao_diff_gpu.rs](../../crates/luxury-render/tests/ssao_diff_gpu.rs) (`1280×720`, реальная геометрия комнат/колонн/ящиков): **Vulkan** `mae=2.6990, psnr_db=33.37, max_diff=79, edge_mae=11.2278 (21 884 px)`, **DX12** `mae=2.7023, psnr_db=33.36, max_diff=79, edge_mae=11.2770 (21 817 px)` — количественное доказательство silhouette bleed от билинейного upsample без bilateral filter, поэтому `half_res_ssao` **остаётся opt-in (`false` по умолчанию)**.
  - **Проверки:** `./tools/build.ps1 -Action verify` (все **12** крейтов, `fmt --check`, `clippy -D warnings`, `luxury-headless` smoke) — **PASS**; `./tools/run-3d-suite.ps1 -Backend both -NoVideo -IncludeExtraGpuSuites` — **PASS**; `luxury-render --lib -- --ignored --test-threads=1` — **`12/12` PASS** (Vk `12.63s`, DX12 `16.99s`); `ssao_diff_gpu -- --ignored` — **PASS** (Vk `0.69s`, DX12 `1.36s`); `openworld_gpu -- --ignored` — **PASS** (Vk `0.61s`, DX12 `1.59s`); `dist/LuxuryEngine-0.1.0-rc1-windows-x64/` (`4/4` SHA-256) **не тронут**; `CAPTURES_EXISTS=False`, `LINGERING_ENGINE_PIDS=0`. `target/` = **`8.785 GiB`** (`9 432 321 119` B, warning `8 GiB` / stop `12 GiB`).

- **M8.6 — Versioned RC Archives, SHA-256 Checksums, Release Notes & Extracted Matrix Verification (Windows x64, 2026-12-20):**
  - **Инструменты и заметки:** добавлены [tools/release-rc.ps1](../../tools/release-rc.ps1) (PS 5.1 AST-clean, ASCII-only; собирает чистый пользовательский zip через `package-player.ps1` без `-IncludeSymbols`, выносит `.pdb` в отдельный `-symbols.zip`, пишет `build-manifest.json` с `source_vcs: "NO_GIT"`, `SHA256SUMS.txt` и копирует `RELEASE_NOTES.md` рядом с zip для совместимости с whitelist `test-package.ps1`) и [RELEASE_NOTES_0.1.0-rc1.md](RELEASE_NOTES_0.1.0-rc1.md) (только проверенные метрики, честные Known Issues & Limits, открытые внешние гейты).
  - **Артефакты (`dist/LuxuryEngine-0.1.0-rc1-windows-x64/`, `47.98 MiB` / `50 307 872` B; `source_vcs: "NO_GIT"`, `rustc 1.99.0`, `x86_64-pc-windows-msvc`, `signed: false`):**
    - `LuxuryEngine-0.1.0-rc1-windows-x64.zip` — **`13 734 872` B (`13.10 MiB`)**, `sha256: 8e21d49dd9fe87ae318da220500bc9c129d6368f93b4784236c6a8d4e076443b` (`18` записей, `0` `.pdb`/исходников/секретов; `luxury-player.exe`, `luxury-editor.exe`, `luxury-server.exe`, `Collect`, `Walk3D`, `manifest.json`, `README.txt`, `THIRD_PARTY_NOTICES.md`).
    - `LuxuryEngine-0.1.0-rc1-windows-x64-symbols.zip` — **`36 562 834` B (`34.87 MiB`)**, `sha256: 6f1eb50519a9b4fc4c5bef35a4267b86c66a87256121c741a7050fbbccfabc56` (`3` `.pdb`: `luxury_editor`, `luxury_player`, `luxury_server`).
    - `build-manifest.json` — **`2 812` B**, `sha256: 8eab3e285ac35707fd1383f8336057dc075cc505878fe40931984f7d6a225250` (`cargo_lock_sha256: 93db55e31da6e792fa1f0fec141cae8f71bdae988145ae377e0cb96d1b120bdc`).
    - `RELEASE_NOTES.md` — **`6 967` B**, `sha256: 5684685f45d9122e4741539176e79cb99af3c4f855e57018eeccaeb79f04e6ce`.
    - `SHA256SUMS.txt` — **`387` B** (все `4/4` проверены независимо).
  - **Проверки распакованного архива (Unicode + пробелы temp, автоочистка):**
    - `SHA256SUMS.txt`: **`4/4` OK**; гигиена zip: **`USER_ZIP_ENTRIES=18 FORBIDDEN=0`**, **`SYMBOLS_ZIP_ENTRIES=3`**; утечки локальных путей/секретов в метаданных: **`METADATA_LEAKS=0`**.
    - [test-archive.ps1](../../tools/test-archive.ps1) (Vulkan, strict round-trip + отказ на подмене/отсутствующих файлах): **`PassedCases=6`** (`extracted=36 239 188` B, 3 отказа: `Hash mismatch`, `Missing checker.png`, `Missing walk.gltf`).
    - [test-package.ps1](../../tools/test-package.ps1) на чистой распаковке: **Headless `17/17` PASS** (`PassedCases=3`), **Vulkan `22/22` PASS** (`PassedCases=6`, `ro-native-smoke` + `editor-native-smoke` `frames=8`), **DX12 `22/22` PASS** (`PassedCases=6`, `ro-native-smoke` + `editor-native-smoke` `frames=8`). `ro-install-acl` (`17 files unchanged`), `ro-migrate-refuse` (`os error 5`), `server-smoke-loopback` (`127.0.0.1:0`, `20` тиков). **`CLEANED_UNICODE_TEMP=True`**, **`LINGERING_ENGINE_PIDS=0`**.
    - Rust-код в M8.6 не менялся (лишняя пересборка workspace не требовалась). `./tools/check-docs.ps1`: **PASS** (`18` md, `848` local links, `7` json).
  - **Диск:** `target/` = **`8.722 GiB`** (`9 364 846 124` B, warning `8 GiB` / stop `12 GiB`); `dist/` = **`660.00 MiB`** (`692 056 363` B, включая старые `dev-*` и новый RC).
  - **Остаётся внешним (`EXTERNAL / NOT RUN`):** `cargo-audit`/CVE, подпись кода/лицензия издателя, ручная 15/30-мин интерактивная сессия + аудио + screen reader, проверка на чистой внешней машине.

- **Flagship 8-Vector Roofline/Overload Suite & Ceiling Optimizations (2026-12-20):**
  - **Модульная архитектура:** `crates/luxury-render/examples/stress_bench/{main,geom,vectors,runner,overload,vram_guard}.rs` (7 GPU-векторов + `adapter.limits()`/`VRAM_BUDGET_GUARD` + таймауты + disjoint `geometry_id` для честной геометрии) и `crates/luxury-runtime/examples/cpu_scaling.rs` (вектор 8: `1 → 4 → 8 → 12` потоков `JobPool::with_threads`, `World3D` тики и `query_aabb`).
  - **Пробитые и исправленные узкие места (0 новых зависимостей, 0 `unsafe`, 0 деградации дефолтного визуала):**
    1. **Skinning (`skin_500`, 500×64-bone):** `write_skin_palette_bytes` ([mesh/mod.rs](../../crates/luxury-render/src/mesh/mod.rs)) переведён на `resize` + запись в смежный срез (убрано 512K вызовов `extend_from_slice`/кадр), побитовая проверка конечности матриц ([metrics.rs](../../crates/luxury-render/src/metrics.rs#L275-L286)), пропуск повторных VB0/VB2/IB привязок в `depth_only_pass` ([cache/passes.rs](../../crates/luxury-render/src/cache/passes.rs#L101-L116)): `enc_ms` **`0.819 → 0.300 ms`** на Vulkan (A/B), `cpu_eng` DX12 **`3.514 → 2.691 ms`** (`-23.4%`), `val_ms` **`0.292 → 0.147 ms`** (`-49.7%`).
    2. **Честный учёт RT VRAM:** добавлены `vram_bytes()` в [culling.rs](../../crates/luxury-render/src/culling.rs), [taa.rs](../../crates/luxury-render/src/taa.rs), [volumetric_fog.rs](../../crates/luxury-render/src/volumetric_fog.rs) и суммирование в [cache/mod.rs](../../crates/luxury-render/src/cache/mod.rs): `res_4k_4x` честно показывает **`853.82 MiB`** вместо заниженных `609.80 MiB` (`+244 MiB` TAA/Hi-Z/Fog/culling).
    3. **Opt-in `half_res_ssao` ([mesh/material.rs](../../crates/luxury-render/src/mesh/material.rs), [cache/targets.rs](../../crates/luxury-render/src/cache/targets.rs#L143-L236), [cache/warmup.rs](../../crates/luxury-render/src/cache/warmup.rs#L127-L132)):** по умолчанию `false` (дефолтные `standard`/`cinematic`/`ultra` без изменений). При включении на `4K 4x MSAA`: Vulkan `SSAO` **`1.051 → 0.315 ms` (`-70.0%`)**, `GPU` **`6.541 → 5.944 ms`** (`152.9 → 168.2 FPS`); DX12 `SSAO` **`0.842 → 0.229 ms` (`-72.8%`)**, `GPU` **`8.462 → 7.488 ms`** (`118.2 → 133.5 FPS`).
    4. **Перегрузка и приоритизация:** добавлен `prioritize_local_lights` ([mesh/lighting.rs](../../crates/luxury-render/src/mesh/lighting.rs), re-export [lib.rs](../../crates/luxury-render/src/lib.rs#L41-L43), unit-тест в [mesh_tests.rs](../../crates/luxury-render/src/mesh_tests.rs)) и `culling.clear_stats()` при пустых `static_groups`. Все **`8/8` `overload_cliffs`** проходят на Vulkan и DX12 (`draws_16385`, `lights_1025`, `lights_2048`, `rt_4097x4097`, `nan_transform`, `inf_light`, `lights_2048_prioritize kept=1024 dropped=1024`, `recovery_after_cliffs`).
    5. **Честный откат регрессии `JobPool`:** попытка поменять `chunk_size` в `jobs.rs` с `.min(grain)` на `.max(grain)` ухудшила `parallel_for_cull_16k` на `12T` (`0.083 → 0.172 ms`) и была **откачена**.
  - **Измеренные точки перелома (`--release`, `RTX 3060`, driver `621.47`, 12 hw threads, без DWM `acquire_ms`):**
    - `dyn_storm_10k` / `16k` (100% движущихся + orbit камеры): Vk `1.705 / 2.483 ms` (`586 / 403 FPS`, `cpu 1.570 / 1.983 ms`); DX12 `2.065 / 2.569 ms` (`484 / 389 FPS`, `cpu 2.174 / 2.489 ms`).
    - `highpoly_1m / 5m / 10m` (реальные `2048`-tri сферы, 4-cascade CSM + Hi-Z + SSAO): Vk `1.518 / 7.041 / 12.488 ms` (`659 / 142 / 80 FPS`); DX12 `1.671 / 6.033 / 12.915 ms` (`599 / 166 / 77 FPS`) — честный потолок треугольников на RTX 3060.
    - `res_1440p_4x / 1x` & `res_4k_4x / 1x`: Vk `3.767 / 3.231 ms` & `6.541 / 5.891 ms` (`5.944 ms` с `half_res_ssao`); DX12 `4.334 / 3.884 ms` & `8.462 / 7.358 ms` (`7.488 ms` с `half_res_ssao`).
    - `mat_64 / 256` (`5 000` inst): Vk `1.741 / 1.908 ms` (`cpu 1.459 / 2.041 ms`, `indirect=64/256`); DX12 `2.351 / 2.474 ms` (`cpu 2.051 / 3.057 ms`).
    - `skin_100 / 500` (реальные `512`-tri, 64 кости, анимация каждый кадр): Vk `1.761 / 7.384 ms` (`568 / 135 FPS`); DX12 `2.119 / 8.157 ms` (`472 / 123 FPS`).
    - `overdraw_1024` (все `1 024` света в фрустуме + `2 000` stacked boxes + `4 096` particles): Vk `3.511 ms` (`285 FPS`, `SceneMain 2.769`); DX12 `4.257 ms` (`235 FPS`, `SceneMain 3.715`).
    - `cpu_scaling` (`12T`): `parallel_for_cull_16k` **`1T 0.429 → 4T 0.138 (3.11×) → 8T 0.090 (4.77×) → 12T 0.086 ms (5.00×)`** (до прогона `5.99× @ 8T`, `5.86× @ 12T`); `parallel_map_alloc_16k` `0.066 → 0.165 ms (0.40×)` (оверхед `Vec`+`Mutex`+`Condvar` на микро-ядре); `world3d_tick` `200/500/1000` тел = `0.787 / 2.220 / 5.895 ms` (`query_aabb` `0.007–0.014 ms`).
  - **Проверки:** `./tools/build.ps1 -Action verify` (все **12** крейтов, `fmt --check`, `clippy -D warnings`, `luxury-render` `43/43` unit + `luxury-headless`) — **PASS**; `./tools/run-3d-suite.ps1 -Backend both -NoVideo -IncludeExtraGpuSuites` — **PASS** (Vk `10/10`, `12/12`, `10/10`, `editor 3/3`, `mcp_write_stdio 1/1`; DX12 `10/10`, `12/12`, `10/10`, `editor 3/3`); `luxury-render -- --ignored --test-threads=1` — **`12/12` PASS** (Vk `9.76s`, DX12 `11.73s`); `openworld_gpu -- --ignored --test-threads=1` — **PASS** (Vk `0.39s`, DX12 `1.05s`); `./tools/check-docs.ps1` — **PASS** (`17` md, `831` links, `7` json); `CAPTURES_EXISTS=False`, `LINGERING_ENGINE_PIDS=0`. `target/` = **`8.721 GiB`** (`9 363 587 421` B, warning `8 GiB` / stop `12 GiB`).

- **Heavy Stress Benchmark (`50 → 10 000` инстансов, `4 → 1 024` динамических светов) & CPU/Upload Optimization (2026-12-20):**
  - **Инструментация и лимиты:** добавлен `crates/luxury-render/examples/stress_bench.rs` (5 тиров: `tier1_50`, `tier2_1k`, `tier3_5k_720p`, `tier3_5k_1080p`, `tier4_10k_720p`, `ultra` для 5k/10k: 4-cascade CSM, Hi-Z, Clustered Forward+, SSAO, Froxel Volumetric Fog, TAA/RCAS, без шума DWM `acquire_ms`); `MAX_SURFACE_3D_DRAWS` поднят `1024 → 16 384` ([lib.rs](../../crates/luxury-render/src/lib.rs), обновлён [tests.rs](../../crates/luxury-render/src/tests.rs)); добавлены `write_buffer_calls` в [metrics.rs](../../crates/luxury-render/src/metrics.rs) и [bench.rs](../../apps/player/src/bench.rs) (+ `event=bench_drift`).
  - **Атрибуция памяти (`806–815 MiB` `PrivateMemorySize64`):** движок отслеживает ровно **`76.66 MiB`** VRAM на `1280×720` (`76.64 MiB` RT + `16 MiB` arena с `0.01 MiB` занято) и **`152.46 MiB`** на `1920×1080`; оставшиеся **`~730 MiB`** — user-mode драйвер NVIDIA Vulkan/DX12, компилятор шейдеров и куча swapchain.
  - **4 оптимизационных шага (0 новых зависимостей, 0 `unsafe`, 0 потерь визуала):**
    1. [metrics.rs](../../crates/luxury-render/src/metrics.rs): некриптографический `FastMap` вместо `SipHash`, `frame_stamp` вместо 2 `HashSet`, удаление лишних `Weak::strong_count()`, 1-слотный MRU-кэш для геометрий/текстур и побитовая проверка конечности матриц (`val_ms` **-76%..-79%**).
    2. [cache/mod.rs](../../crates/luxury-render/src/cache/mod.rs), [cache/init.rs](../../crates/luxury-render/src/cache/init.rs), [cache/resources.rs](../../crates/luxury-render/src/cache/resources.rs), [mesh/mod.rs](../../crates/luxury-render/src/mesh/mod.rs), [culling.rs](../../crates/luxury-render/src/culling.rs): `FastMap` во всех GPU-кэшах и bucket-lookup, стековая упаковка `[u8; 100]` / `[u8; 48]` / `[u8; 20]` вместо пофлоатного `extend_from_slice`, `reserve` перед циклом (`prep_ms` **-33%..-51%**).
    3. [volumetric_fog.rs](../../crates/luxury-render/src/volumetric_fog.rs), [taa.rs](../../crates/luxury-render/src/taa.rs), [clustered.rs](../../crates/luxury-render/src/clustered.rs), [cache/encode.rs](../../crates/luxury-render/src/cache/encode.rs): кэширование steady-state `BindGroup` в Volumetric Fog и TAA (убраны 3 `create_bind_group`/кадр, `Vec::with_capacity(52)` и production `.expect()`), `encoder.clear_buffer` вместо `write_buffer` 16 B, пропуск пустой записи `sprite_camera_buffer` и исправление двойного учёта upload-байтов в телеметрии (`encode.rs` `951` строк всего).
    4. [culling.rs](../../crates/luxury-render/src/culling.rs), [cache/resources.rs](../../crates/luxury-render/src/cache/resources.rs), [cache/encode.rs](../../crates/luxury-render/src/cache/encode.rs): пропуск повторной загрузки неизменившегося `cull_items_buffer` (`-480 KiB` / `-30%` реального upload на `10k` через точное сравнение байтов + swap), сортировка `dynamic_draws`/`skinned_draws` по `(mat_key, geometry_id)` с пропуском повторных `set_bind_group(1)` (`bgs`: `40 → 25`, `write_calls`: `19.4 → 12.4`).
  - **Before (1 прогон) → After (медиана `3 × 584` steady-кадров, `--release`, `RTX 3060`, driver `621.47`, `draws=24 indirect=9 pipes=6` на `1k–10k`):**
    - **Vulkan `tier3_5k_720p` (`5 000` inst, `512` lights, `ultra`):** `cpu_eng` **`1.560 → 1.054 ms`** (**`-32.4%`**, `p50=0.980`, `p95=1.184`, `p99=1.461`; `val 0.404→0.101`, `prep 0.467→0.340`, `enc 0.243→0.137`, `sub 0.446→0.478`), `GPU total_frame_ms=1.272 ms` (`786.2 FPS`, `Main=0.833`, `SSAO=0.112`, `CC=0.083`).
    - **Vulkan `tier3_5k_1080p` (`1920×1080`, `5 000` inst, `512` lights, `ultra`):** `cpu_eng` **`1.872 → 1.204 ms`** (**`-35.7%`**, `p50=0.969`, `p95=2.028`, `p99=2.714`), `GPU total_frame_ms=2.198 ms` (`455.0 FPS`, `Main=1.543`, `SSAO=0.229`, `CC=0.084`).
    - **Vulkan `tier4_10k_720p` (`10 000` inst, `1 024` lights, `ultra`):** `cpu_eng` **`2.918 → 1.586 ms`** (**`-45.6%`**, `p50=1.543`, `p95=1.982`, `p99=2.341`; `val 0.827→0.203`, `prep 1.005→0.544`, `enc 0.408→0.215`, `sub 0.678→0.624`), `GPU total_frame_ms=1.564 ms` (`639.4 FPS`, `Main=0.993`, `SSAO=0.114`, `CC=0.151`).
    - **DX12 `tier3_5k_720p` (`5 000` inst, `512` lights, `ultra`):** `cpu_eng` **`1.950 → 1.664 ms`** (**`-14.7%`**, `p50=1.392`, `p95=3.946`, `p99=4.552`), `GPU total_frame_ms=1.523 ms` (`656.6 FPS`, `Main=1.026`, `SSAO=0.121`, `CC=0.086`).
    - **DX12 `tier3_5k_1080p` (`1920×1080`, `5 000` inst, `512` lights, `ultra`):** `cpu_eng` **`2.741 → 2.306 ms`** (**`-15.9%`**, `p50=1.798`, `p95=4.643`, `p99=5.146`), `GPU total_frame_ms=2.853 ms` (`350.5 FPS`, `Main=2.163`, `SSAO=0.208`, `CC=0.086`).
    - **DX12 `tier4_10k_720p` (`10 000` inst, `1 024` lights, `ultra`):** `cpu_eng` **`3.035 → 1.794 ms`** (**`-40.9%`**, `p50=1.737`, `p95=2.096`, `p99=2.657`), `GPU total_frame_ms=1.895 ms` (`527.7 FPS`, `Main=1.209`, `SSAO=0.100`, `CC=0.149`).
    - `tier1_50` After (median): Vulkan `cpu=0.509 ms`, `gpu=0.401 ms` (`2493.8 FPS`); DX12 `cpu=0.766 ms`, `gpu=0.469 ms` (`2132.2 FPS`). `tier2_1k`: Vulkan `cpu=0.645 ms`, `gpu=0.828 ms` (`1207.7 FPS`); DX12 `cpu=1.231 ms`, `gpu=1.312 ms` (`762.2 FPS`).
  - **Проверки:** `./tools/build.ps1 -Action verify` (все **12** крейтов, `fmt --check`, `clippy -D warnings`, `luxury-headless` smoke) — **PASS**; `./tools/run-3d-suite.ps1 -Backend both -NoVideo -IncludeExtraGpuSuites` — **PASS** (Vulkan: `10/10`, `12/12`, `10/10`, `editor 3/3`, `mcp_write_stdio 1/1`; DX12: `10/10`, `12/12`, `10/10`, `editor 3/3`); `luxury-render -- --ignored --test-threads=1` — **`12/12` PASS** (Vulkan `10.68s`, DX12 `12.47s`); `openworld_gpu -- --ignored --test-threads=1` — **PASS** (Vulkan `0.40s`, DX12 `1.13s`); `./tools/check-docs.ps1` — **PASS** (`17` md, `814` links, `7` json); `captures/` удалена, `0` оставшихся процессов `luxury-*`. `target/` = **`8.707 GiB`** (`9 348 598 899` B, warning `8 GiB` / stop `12 GiB`).
  - *(Примечание: `upload_bytes` `2.15M → 1.11M` на `10k` включает и исправление двойного учёта в `encode.rs` (~`1.59M` реальных B до фикса → `1.11M` после, чистая экономия `-480 KiB` на `cull_items_buffer`).)*

- **M8.5 — GPU-сьюты после M8.4, `BenchRecorder`, Release Soak `3000f` & Offline Quickstart (2026-12-20):**
  - **GPU-сьюты (RTX 3060, driver `621.47`, после M8.4-фиксов):** `./tools/run-3d-suite.ps1 -Backend both -NoVideo -IncludeExtraGpuSuites`, `luxury-render -- --ignored` и `openworld_gpu -- --ignored` — **ALL PASS** на **Vulkan** (`polygon3d_gpu` `10/10`, `suite3d_gpu` `12/12`, `scene3d_mesh_playable_gpu` `10/10`, `luxury-editor` `3/3`, `mcp_write_stdio` `1/1`, `luxury-render` `12/12`, `openworld_gpu` `1/1`) и **DX12** (`10/10`, `12/12`, `10/10`, `3/3`, `12/12`, `1/1`).
  - **Release Soak `3000` кадров & `BenchRecorder` (`polygon3d-project`, `--no-audio`, `immediate`, `2983` steady, `profiled_frames=2984`):**
    - **Vulkan (`16.15s`):** `wall_avg=5.091 ms` (`196.4 FPS`), `p50=1.382`, `p95=16.149`, `p99=28.363`, `max=70.504` (`acquire_ms=69.142` DWM); GPU `total_sample_ms=0.561` / `total_frame_ms=0.467` (**`ShadowC2`: `0.031 → 0.008 ms/frame`**, **`ShadowC3`: `0.035 → 0.004 ms/frame`**); память: `early@2.37s WS=325.74 / Priv=815.32 MiB` → `mid@8.16s WS=324.34 / Priv=812.45 MiB` → `end@15.98s WS=289.67 / Priv=769.71 MiB` (`mid - early = -1.40 / -2.87 MiB`, плато без утечки).
    - **DX12 (`18.79s`):** `wall_avg=5.571 ms` (`179.5 FPS`), `p50=2.268`, `p95=20.563`, `p99=28.892`, `max=41.227` (`acquire_ms=39.106` DWM); GPU `total_sample_ms=0.687` / `total_frame_ms=0.559` (**`ShadowC2`: `0.040 → 0.010 ms/frame`**, **`ShadowC3`: `0.044 → 0.006 ms/frame`**); память: `early@2.82s WS=364.21 / Priv=805.95 MiB` → `mid@9.41s WS=364.67 / Priv=806.14 MiB` → `end@18.64s WS=292.75 / Priv=733.40 MiB` (`mid - early = +0.46 / +0.19 MiB`, плато без утечки).
    - `0` паник, `0` ошибок в `stderr`, `LINGERING_PIDS=0`, temp очищен. Ограничение: `bench.rs` не делит `p50/p95/p99` на раннее/позднее окно.
  - **Quickstart & найденный баг `UndoOp::RestoreScene3D`:**
    - Прогнаны команды `--validate-project`, `--cook-cache`, `--simulate-game`, `--simulate-game3d`, `luxury-headless`, `game-sdk-template` — **PASS**.
    - `luxury-editor --headless-check` на копии `gltf-walk-project` (Schema `6`) **упал**: `SetBody3D` поднимал `schema_version` (`6 → 11`), но `UndoOp::RestoreScene3D` не сохранял `before_schema_version`, оставляя `dirty=true`. Исправлено в [types.rs](../../crates/luxury-scene/src/gateway/types.rs#L322), [mod.rs](../../crates/luxury-scene/src/gateway/mod.rs#L341-L346) и [ops.rs](../../crates/luxury-scene/src/gateway/ops.rs#L783-L788), добавлен регрессионный тест `undo_restores_schema_version_on_gltf_walk_project` ([migration.rs](../../crates/luxury-scene/tests/migration.rs)); повторный `luxury-editor --headless-check` → **`event=editor_headless_pass edit=true undo=true dirty=false`**.
    - В [QUICKSTART.md](../dev/QUICKSTART.md) обновлены `schema_version 1..=11`, `8 MiB scene`, `11 read-only tools`; в [ROADMAP.md](ROADMAP.md#L164) строка **M8.1** синхронизирована с `ADR-022` (Windows x64-only, `Vulkan > DX12`).
  - **Проверки:** `./tools/build.ps1 -Action verify` (все **12** крейтов, `migration` `5/5`, `luxury-headless` smoke) — **PASS**. `target/` = **`8.518 GiB`** (`9 145 926 311` B, warning `8 GiB` / stop `12 GiB`).

- **M8.2 Closure (DX12 + `luxury-editor` + `luxury-server`) & Offline `THIRD_PARTY_NOTICES.md` (2026-12-20):**
  - **[THIRD_PARTY_NOTICES.md](../architecture/THIRD_PARTY_NOTICES.md):** добавлена поимённая таблица всех **20** прямых внешних крейтов workspace (версии и SPDX-выражения получены из `cargo metadata --offline --locked --filter-platform x86_64-pc-windows-msvc`, `205` внешних крейтов, `0` без поля `license`, `Cargo.toml`/`Cargo.lock` не менялись).
  - **[test-package.ps1](../../tools/test-package.ps1):** добавлена `Test-BundledCompanionBinaries` (`editor-help`, `editor-native-smoke` на отдельной копии `gltf-walk-project`, `server-smoke-loopback` на `127.0.0.1:0 --smoke-ticks 20`, `server-bad-flag`).
  - **Свежий полный release-пакет с M8.4-фиксами** (`player` + `editor` + `server` + `Collect` + `Walk3D` + `Symbols` + `Notices`, во временную директорию с автоочисткой):
    - **Headless:** **`17/17` PASS** (`0` FAIL, `0` LIMITED; `PassedCases=3`);
    - **Native Vulkan (`-NoAudio`):** **`22/22` PASS** (`0` FAIL, `0` LIMITED; `PassedCases=6`, `editor-native-smoke` `frames=8`, `ro-integrity-after` `19 files unchanged`);
    - **Native DX12 (`-NoAudio`):** **`22/22` PASS** (`0` FAIL, `0` LIMITED; `PassedCases=6`, `editor-native-smoke` `frames=8`, `ro-integrity-after` `19 files unchanged`);
    - `LINGERING_LUXURY_PROCESSES=0`, `CLEANED_PKG_TEMP=true`. `target/` = **`8.497 GiB`** (`9 123 741 029` B, warning `8 GiB` / stop `12 GiB`).
  - **Внешние гейты (не трогались):** `cargo-audit` / CVE scan и подпись релизов (`EXTERNAL / NOT RUN`).

- **M8.4 — Offline Security Audit & Adversarial Matrix (MCP, Scene, Assets, 2026-12-20):**
  - **Новые adversarial-наборы тестов (без дублирования существующих):**
    - [security_matrix.rs (`luxury-assets`)](../../crates/luxury-assets/tests/security_matrix.rs) (`2/2` PASS): 25 векторов обхода glTF buffer/image URI (`../`, `..\`, `sub\tri.bin`, `C:\`, `C:tri.bin`, `\Windows\win.ini`, `/etc/passwd`, `\\?\`, `\\server\share`, NTFS ADS `:stream`, trailing `.`/` `, `CON`/`NUL`/`COM1`/`LPT1`/`CONIN$`, `file://`, `http://`, `data:`, `\0`, `./`, `//`) + усечённые/искажённые WAV (все префиксы и `u32::MAX`) и glTF.
    - [security_matrix.rs (`luxury-scene`)](../../crates/luxury-scene/tests/security_matrix.rs) (`3/3` PASS): Windows/ADS-эскейпы в `validate_relative_path` (`28` векторов), атомарный откат batch с `NaN` в `CommandGateway::apply`, `RevisionConflict`, `IdempotencyConflict` / replay, `PlayActive` и отказ на glTF URI traversal без fallback к `std::fs`.
    - [mcp_security_matrix.rs (`luxury-player`)](../../apps/player/tests/mcp_security_matrix.rs) (`1/1` PASS): реальный subprocess `--mcp-stdio` — prompt injection в имени сущности остаётся строкой, `tools/list` не содержит `shell`/`exec`/`eval`/`install`/`fetch`/`http`/`apply`/`undo`/`save`/`delete`/`grant`, прямой вызов `scene.apply` отклонён JSON-RPC error, `LUXURY_TEST_SECRET_TOKEN` не утекает в `stdout`/`stderr`, битый JSON и невалидные UTF-8 байты (`0xFF 0xFE 0xFD`) не вызывают панику, каждая строка `stdout` — валидный JSON-RPC 2.0.
  - **Найденные и закрытые дыры (3 корневых фикса):**
    1. [parse.rs (`luxury-assets`)](../../crates/luxury-assets/src/gltf/parse.rs#L14-L66): `check_relative_uri` пропускал `sub\tri.bin` (подтверждено падением теста до фикса!), drive-relative/root-relative пути (`C:x`, `\Windows\win.ini`, `/etc/passwd`), UNC/device, NTFS ADS (`:`), trailing `.`/` `, зарезервированные имена Windows. Усилена строгой проверкой portable relative path до вызова `read`.
    2. [lib.rs (`luxury-scene`)](../../crates/luxury-scene/src/lib.rs#L155-L162): удалён небезопасный fallback `.or_else(|_| luxury_assets::load_gltf(...))` (который через `std::fs::File::open` мог обойти `cap_std` + `is_reparse` при отказе capability-загрузки `.gltf`).
    3. [cook.rs (`luxury-scene`)](../../crates/luxury-scene/src/cook.rs#L123-L129): добавлена проверка `validate_relative_path(&uri)` до вызова `read_regular_bounded` в цикле хэширования зависимостей кэша.
  - **Офлайн-проверка зависимостей / `Notices`:** `Cargo.lock` содержит только `registry+https://github.com/rust-lang/crates.io-index` (`NON_CRATES_IO_SOURCES=0`, `GIT_DEPS_COUNT=0`, `11` внутренних `path=` зависимостей workspace). В [THIRD_PARTY_NOTICES.md](../architecture/THIRD_PARTY_NOTICES.md) указаны сводные счётчики (`205`/`173`/`196`) и 5 особых лицензий, но `13` прямых внешних имён (`cap-fs-ext`, `cap-std`, `glam`, `hecs`, `image`, `pollster`, `rmcp`, `serde`, `serde_json`, `sha2`, `skrifa`, `tokio`, `uuid`) не перечислены поимённо — зафиксировано как долг документации к релизу. **`cargo-audit` локально не установлен → `EXTERNAL / NOT RUN`.**
  - **Проверки:** `./tools/build.ps1 -Action verify` (все **12** крейтов, `fmt --check`, `clippy -D warnings`, `luxury-headless` smoke) — **PASS**. `target/` = **`8.500 GiB`** (`9 126 685 428` B, warning `8 GiB` / stop `12 GiB`). GPU-тесты не запускались (код `luxury-render` не менялся).

- **M8.2 — Матрица упаковки и отказоустойчивости релиза (Windows x64, 2026-12-20):**
  - **Расширен [test-package.ps1](../../tools/test-package.ps1)** (совместим с PS 5.1 и `test-archive.ps1`, добавлен `-KeepArtifacts` — по умолчанию temp-папка удаляется в `try/finally` со снятием ACL и проверкой оставшихся PID):
    - foreign `cwd` (путь с пробелами и кириллицей) теперь проверяется на строгое отсутствие записей (`cwd=empty`); `LUXURY_PLAYER_SETTINGS` изолирован в отдельной `user settings`;
    - реальный **NTFS Deny-Write ACL** через .NET `DirectorySecurity` (`ContainerInherit | ObjectInherit`, `Write | DeleteSubdirectoriesAndFiles | Delete`, без mojibake на кириллических путях и с `probe` проверкой реального отказа записи) + `IsReadOnly` на файлах: `ro-help`, `ro-validate-*`, `ro-sim-*`, `ro-migrate-refuse`, `ro-native-smoke` и `ro-integrity-after` (`SHA-256` всех 16 файлов без изменений);
    - fault-кейсы на изолированных копиях: `fault-missing-asset`, `fault-corrupt-manifest`, `fault-future-schema` (`schema_version: 99`), с проверкой ненулевого exit code, отсутствия `panicked at`/`RUST_BACKTRACE`, отсутствия GPU-инициализации и неизменности файлов.
  - **Найденный и исправленный баг (`luxury-scene`):** первый прогон `test-package.ps1` на `dist/dev-70cd6cecbc504fc585b0bf76419aa6a0` поймал `FAIL: fault-missing-asset` — `load_project` возвращал голое OS-сообщение (`os error 2`) без пути ассета. В [lib.rs](../../crates/luxury-scene/src/lib.rs) и [capability.rs](../../crates/luxury-scene/src/capability.rs) добавлен `with_path_context` (сохраняет `io::ErrorKind` и добавляет `'Manifest ...'`, `'Scene ...'`, `'Asset ...'`); `invalid` в `lib.rs` переведён на `impl Into<String>` (попутно убраны 5 лишних `&format!` в `capability.rs`, `cook.rs`, `lib.rs`). Ужесточён unit-тест `fixture_load_roundtrip_and_file_failures`.
  - **Аудит записей (не баг startup):** `player.settings.json` пишется в `LUXURY_PLAYER_SETTINGS` / `%APPDATA%\LuxuryEngine\`, `clear-color.txt` грузится только относительно `current_exe()` без fallback на CWD. Единственная запись по относительному пути — `F9` `export_profiler_trace` (`luxury_trace.json` в CWD, [app_3d.rs](../../apps/player/src/app_3d.rs#L391)), при read-only CWD логирует `event=trace_export_error` без паники.
  - **Проверки:**
    - `./tools/build.ps1 -Action verify` (все **12** крейтов, `fmt --check`, `clippy -D warnings`, `luxury-headless` smoke) — **PASS**.
    - Свежий release-пакет `luxury-player` (`-IncludeSymbols -IncludeCollect -IncludeWalk3D -IncludeNotices`, во временную папку с автоудалением):
      - `-Headless -RequireCollect -RequireWalk3D`: **`14/14` PASS** (`0` FAIL, `0` LIMITED; `PassedCases=3`);
      - `-Backend vulkan -RequireCollect -NativeCollect -RequireWalk3D -NativeWalk3D -NoAudio`: **`18/18` PASS** (`0` FAIL, `0` LIMITED; `PassedCases=6`), `ro-native-smoke` `exit=0`, `16 files unchanged`, `fault-missing-asset` содержит `'assets/walk.gltf'`, `ro-migrate-refuse` `exit=1` (`os error 5`, без `.bak` и паники).
    - `./tools/build.ps1 -Action report`: `target/` = **`8.447 GiB`** (`9 070 198 417` B, warning `8 GiB` / stop `12 GiB`).
    - **Не запускалось:** нативная M8.2-матрица на **DX12** (прогнана на Vulkan), проверка `luxury-server.exe`/`luxury-editor.exe` в матрице `test-package.ps1`, новый вывод `bench.rs` (`ms_per_sample`/`ms_per_frame`) и оконный `luxury-editor --smoke`.

- **M8.3 — End-to-End Scene Schema Migration (`1..=10 → 11`), Future-Version Refusal & Backup-Safe Upgrade (2026-12-20):**
  - **Телеметрия `BenchRecorder` ([bench.rs](../../apps/player/src/bench.rs)):** вывод `PassAccum` расширен до двух честных метрик на GPU-проход — `ms_per_sample` (`sum_ms / samples`) и амортизированной `ms_per_frame` (`sum_ms / profiled_frames`), плюс `profiled_frames`, `total_sample_ms` и `total_frame_ms` (без изменения поведения рендера).
  - **`luxury-scene` ([migrate.rs](../../crates/luxury-scene/src/migrate.rs), [document/mod.rs](../../crates/luxury-scene/src/document/mod.rs), [gateway/mod.rs](../../crates/luxury-scene/src/gateway/mod.rs), [lib.rs](../../crates/luxury-scene/src/lib.rs), [migration.rs](../../crates/luxury-scene/tests/migration.rs)):**
    - Добавлены `MigrationReport`, `migrate_scene_to` и `migrate_project_on_disk` (без новых зависимостей: `session_id`/`request_key` выводятся через существующий `sha2::Sha256` и `Uuid::from_bytes`, запись идёт через `ProjectOwner` + `CommandGateway::save` с атомарной ротацией `.bak` и откатом).
    - Явный отказ от будущих версий (`manifest > 1`, `scene > 11`) с сообщением `Unsupported ... schema_version: future version {v} exceeds max supported ...` без изменения файлов и без создания `.bak`; запрет downgrade/нулевой версии/повторного сохранения неизменённой сцены.
    - Добавлен `CommandGateway::migrate_schema(target_version)` (блокируется во время `play_active`, один шаг `revision += 1`, помечает `dirty`).
  - **`luxury-player` ([cli.rs](../../apps/player/src/cli.rs), [main.rs](../../apps/player/src/main.rs), [tests.rs](../../apps/player/src/tests.rs)):** добавлен headless CLI `--migrate-project --project <root>` (без GPU/окна, конфликты с GPU/MCP/прочими headless-флагами отклоняются).
  - **`luxury-editor` ([ui.rs](../../apps/editor/src/ui/mod.rs), [ui_panels.rs](../../apps/editor/src/ui_panels.rs), [project_export.rs](../../apps/editor/src/project_export.rs), [tests.rs](../../apps/editor/src/tests.rs)):** добавлен бейдж `Schema vN` и кнопка `Upgrade → v11` (`UiAction::MigrateSchema` через `CommandGateway::migrate_schema`, заблокирована в play-режиме; сохранение через `Save`/`Ctrl+S`), исправлен устаревший doc-комментарий `Schema 9 → 11` в `project_export.rs:21`.
  - **Проверки:**
    - `./tools/build.ps1 -Action verify` (все **12** крейтов, `fmt --check`, `clippy -D warnings`, `luxury-headless` smoke) — **PASS** (`luxury-scene` `51+12+4+2+1`, `luxury-player` `22+13+12+10+2+1+1+...`, `luxury-editor` `21/21` + `3` GPU/`1` stdio ignored, `luxury-render` `42/42` + `12` GPU ignored, `luxury-runtime` `112/112`, `luxury-mcp` `32/32`, `luxury-core` `21/21`, `luxury-assets` `18/18`, `luxury-net` `8/8`, `luxury-server` `4/4`, `game-sdk-template` `1/1`).
    - CLI smoke `luxury-player --migrate-project` на временной копии `samples/cube3d-project`: первый прогон `from=5 to=11 changed=true backup=true steps=6` (`main.scene.json.bak` побайтово совпал с исходником), повторный `from=11 to=11 changed=false backup=false steps=0`, подменённая `schema_version: 99` → exit `1`, файл не изменён, `.bak` не создан.
    - `openworld_gpu -- --ignored --test-threads=1` — **PASS** на **Vulkan** (`0.49s`) и **DX12** (`1.25s`).
    - `./tools/check-docs.ps1` — **PASS** (`17` Markdown, `777` ссылок, `7` JSON). `target/` = **`8.446 GiB`** (`9 068 742 694` B, warning `8 GiB` / stop `12 GiB`).
    - **Не запускалось:** `luxury-render -- --ignored` и полный `run-3d-suite.ps1` (рендер-пайплайн не менялся), GPU-бенчмарк (неграфический срез).

- **Render-Pipeline Audit & Hot-Path Remediation (2026-12-20):**
  - **Стандарты ([AGENTS.md](../../AGENTS.md)):** согласованы без дублирования steady-state hot-path budget, DOD/SoA/`SlotArena`, GPU batching/instancing/`draw_indexed_indirect`/WGSL alignment (`bytemuck = 1.25.2` транзитивно в `Cargo.lock`, не добавлялся), `[workspace.lints.rust] unsafe_code = "forbid"`, строгий запрет `unwrap`/`expect`/`todo!`/`unimplemented!`/`panic!` в production `runtime`/`render` и замер производительности строго в `--release` (`lto = "thin"`).
  - **Устранённые узкие места (6 шагов, по 1 ботлнеку):**
    1. [culling.rs](../../crates/luxury-render/src/culling.rs): `pack_cull_params` на стековом `[u8; 96]` вместо `Vec::with_capacity(96)` + удалены все 3 `.expect()` (`build_hiz_pyramid`/`insert`/`let Some`).
    2. [clustered.rs](../../crates/luxury-render/src/clustered.rs), [mesh/mod.rs](../../crates/luxury-render/src/mesh/mod.rs), [shadow.rs](../../crates/luxury-render/src/shadow.rs), [cache/mod.rs](../../crates/luxury-render/src/cache/mod.rs), [cache/init.rs](../../crates/luxury-render/src/cache/init.rs): стековые `[u8; N]` для `cluster_params` (`128` B), `lighting` (`272` B), `shadow_pass` (`288` B), `caster` (`80` B) и запись `local_lights` через переиспользуемый `local_lights_scratch`.
    3. [cache/resources.rs](../../crates/luxury-render/src/cache/resources.rs) + [cache/mod.rs](../../crates/luxury-render/src/cache/mod.rs): переиспользование `PreparedMeshPass` и `occluder_candidates_scratch` внутри `GpuRenderCache` (убрано 7+ свежих `Vec` на кадр), удалены `.expect()` на `#L636, #L640`.
    4. [cache/encode.rs](../../crates/luxury-render/src/cache/encode.rs) (`995` строк всего / `959` prod) + [cache/passes.rs](../../crates/luxury-render/src/cache/passes.rs): удалены все production `.expect()` (явные `io::Error::other`/early return) и лишние `.clone()` `TextureView`/`BindGroup`.
    5. [play3d.rs](../../crates/luxury-runtime/src/play3d.rs): `assemble_play_frame` принимает `FrameSnapshot3D` по значению (убраны `.clone()` `particles`, `terrain`, `foliage`, `water`).
    6. [app_3d.rs](../../apps/player/src/app_3d.rs): пропущены аллокации `voices`, `eval`, `audio2_gains` при пустом `emitters_doc`.
  - **Проверки:** `./tools/build.ps1 -Action verify` (все **12** крейтов + `luxury-headless`) — **PASS**; `luxury-render -- --ignored` — **`12/12` PASS** на **Vulkan** (`13.29s`) и **DX12** (`15.82s`); `openworld_gpu -- --ignored` — **PASS** на **Vulkan** (`1.07s`) и **DX12** (`1.25s`). `target/` = **`8.414 GiB`** (`9 034 138 050` B, warning `8 GiB` / stop `12 GiB`).
  - **Before → After `--release` (`NVIDIA GeForce RTX 3060`, `1280×720`, `msaa=4x`, `Immediate`, `--no-audio`):**
    - `gltf-walk-project` Vulkan (`180` frames): baseline (`exe` от `2026-12-09`) `cpu_avg_ms=0.10`, `render_avg_ms=2.24`, `wall_avg_ms=2.49` (`401.7 FPS`, `p95=10.47`) → after (Run 2, `180f`) `cpu_avg_ms=0.08`, `render_avg_ms=2.31`, `wall_avg_ms=2.53` (`396.0 FPS`, `p95=10.84`); steady `600f`: `cpu_avg_ms=0.11`, `render_avg_ms=2.39`, `wall_avg_ms=2.69` (`371.7 FPS`, `p95=10.71`).
    - `gltf-walk-project` DX12 (`180` frames): baseline `cpu_avg_ms=0.08`, `render_avg_ms=3.35`, `wall_avg_ms=3.54` (`282.5 FPS`) → after `180f` `cpu_avg_ms=0.10`, `render_avg_ms=3.75`, `wall_avg_ms=3.98` (`251.0 FPS`); steady `600f`: `cpu_avg_ms=0.09`, `render_avg_ms=3.69`, `wall_avg_ms=3.89` (`256.9 FPS`, `p95=10.91`).
    - `polygon3d-project` Vulkan (`600f`): `cpu_avg_ms=0.20`, `render_avg_ms=4.17`, `wall_avg_ms=4.56` (`219.2 FPS`, `fps_1pct_low=45.5`, `p95=12.93`, `p99=15.63`).
    - **Не измерено:** per-pass GPU breakdown из `GpuTimestampProfiler` и точные счётчики draw/indirect/pipeline/bind-group switches (CLI `--benchmark-frames` их пока не логирует).

- **`render_3d` Deep Dive, `p95` Spike Attribution & Cached Validation (2026-12-20):**
  - **Модули:** выделен [post_encode.rs](../../crates/luxury-render/src/cache/post_encode.rs) (`188` prod; [encode.rs](../../crates/luxury-render/src/cache/encode.rs) снижен до `882` prod / `916` всего), добавлены [metrics.rs](../../crates/luxury-render/src/metrics.rs) (`RenderFrameMetrics`, ABA-safe `Weak`-кэш `ValidatedSurfaceCache` + unit-тест) и [bench.rs](../../apps/player/src/bench.rs) (`203` prod, предаллоцированный `BenchRecorder` с разбивкой фаз, GPU passes, draw/indirect/switches и top-5 спайков; [app.rs](../../apps/player/src/app.rs) `831` prod).
  - **Изменения:** в [profiler.rs](../../crates/luxury-render/src/graph/profiler.rs) и [culling.rs](../../crates/luxury-render/src/culling.rs) `mpsc::sync_channel(1)` заменён на предсозданные `Arc<AtomicU8>`, `last_profile.passes` переиспользуется; в [lib.rs](../../crates/luxury-render/src/lib.rs) и [cache/resources.rs](../../crates/luxury-render/src/cache/resources.rs) убрана двойная `inst.validate()` и per-frame `HashSet` через `validate_surface_3d_budget_cached`; в [encode.rs](../../crates/luxury-render/src/cache/encode.rs) амортизированы дальние каскады CSM (`C2=4, C3=8`); в [passes.rs](../../crates/luxury-render/src/cache/passes.rs) убраны повторные `set_vertex_buffer(0)`/`set_index_buffer` в `encode_occluder_depth_pass`.
  - **Доказанная причина `p95`/`p99` спайков:** 70–91% пиков в `Immediate` и `Mailbox` (Vulkan & DX12) приходится на `acquire_ms` (`surface.get_current_texture()`: `21.1/23.4 ms` Vulkan `Mailbox`, `7.5/10.7 ms` DX12 `Mailbox`; `poll_ms <= 0.12 ms`) — ожидание Windows DWM/swapchain, блокирующих `poll`/readback в кадре нет.
  - **Before → After (медиана 3 × 599 steady-кадров, `--release`, `RTX 3060`, `1280×720`, `Immediate`):**
    - `polygon3d` Vulkan `4x`: `validate_ms 0.180 → 0.016` (`-91%`), `prepare_ms 0.391 → 0.212` (`-46%`), `p50 1.744 → 1.645`, `wall_avg 4.425 → 4.167 ms` (`226.0 → 240.0 FPS`), `p95 13.525 → 13.377`, `p99 22.440 → 21.570`, `1% low 42.0 → 43.0`; GPU `1.174 ms` (`SceneMain 0.60 ms`, `SSAO 0.20 ms`, `ShadowC0..C3 0.085/0.036/0.053/0.053 ms`, `HiZ 0.045 ms`, `PostTonemap 0.034 ms`, `DepthPrepass 0.028 ms`, `OccluderPreZ 0.023 ms`).
    - `polygon3d` Vulkan `1x`: `validate_ms 0.188 → 0.013` (`-93%`), `prepare_ms 0.428 → 0.208` (`-51%`), `wall_avg 5.927 → 3.803 ms` (`168.7 → 263.0 FPS`; GPU `1.029 ms`, `SceneMain 0.45 ms`).
    - `gltf-walk` Vulkan `4x`: `validate_ms 0.010 → 0.008`, `prepare_ms 0.211 → 0.192`, `p50 1.310 → 1.135`, `p95 11.423 → 10.441`, `wall_avg 3.042 → 2.346 ms` (`328.7 → 426.3 FPS`, `1% low 78.2 → 88.8`).
    - `gltf-walk` DX12 `4x`: `validate_ms 0.014 → 0.013`, `prepare_ms 0.319 → 0.308`, `encode_ms 0.220 → 0.209`, `submit_ms 0.880 → 0.832`, `p50 2.006 → 1.852`, `p95 10.430 → 10.085`, `wall_avg 3.555 → 3.312 ms` (`281.3 → 302.0 FPS`).
  - **Проверки:** `./tools/build.ps1 -Action verify` (все **12** крейтов, `luxury-render` `42/42` + `luxury-headless`) — **PASS**; `luxury-render -- --ignored` — **`12/12` PASS** на **Vulkan** (`11.90s`) и **DX12** (`14.34s`); `openworld_gpu -- --ignored` — **PASS** на **Vulkan** (`0.47s`) и **DX12** (`1.22s`). `target/` = **`8.417 GiB`** (`9 038 156 938` B).


- **Full Engine Review & Fixes (2026-12-10, аудит и исправления по всем 12 крейтам):**
  - **Безопасность, overflow и panic-safety:** в [luxpak.rs](../../crates/luxury-assets/src/luxpak.rs) добавлены `checked_mul`/`checked_add` против wraparound TOC/entry offset и лимиты `MAX_COMPRESSED_ENTRY_BYTES`/`MAX_DECOMPRESSED_ENTRY_BYTES` на `open()` (+ тест `luxpak_rejects_crafted_toc_overflow_and_oversized_entry_lengths`); в [parse.rs](../../crates/luxury-assets/src/gltf/parse.rs) — `checked_mul` для буферных смещений glTF-аксессоров; в [stdio.rs](../../crates/luxury-mcp/src/stdio.rs) — восстановление mutex через `PoisonError::into_inner`; в [collision.rs](../../crates/luxury-runtime/src/world3d/collision.rs) убран `.unwrap()` в `clip_poly_plane`.
  - **Day/Night свет, облака и VRAM-телеметрия:** в [play3d.rs](../../crates/luxury-runtime/src/play3d.rs) `snapshot_frame` обновляет `lighting.light_color = sky.sun_color` и `lighting.ambient = sky.ambient` (+ тест `day_night_cycle_updates_sun_color_and_ambient_between_noon_and_midnight`); добавлен `Renderer::set_sky_time` ([lib.rs](../../crates/luxury-render/src/lib.rs), [app_3d.rs](../../apps/player/src/app_3d.rs)) и учёт `render_target_vram_bytes` + `VramStats::total_vram_bytes()` ([allocator.rs](../../crates/luxury-render/src/allocator.rs), [cache/mod.rs](../../crates/luxury-render/src/cache/mod.rs)), давший `17.58 MiB` в `openworld_gpu`. Исправлен `fov_y: 60.0` в [apps/player/src/tests.rs](../../apps/player/src/tests.rs).
  - **Сетевой античит и client-side reconciliation:** [client.rs](../../crates/luxury-net/src/client.rs) интегрирует `ClientPredictor::push_and_predict`/`reconcile`/`decay_visual_error` и `local_predicted_pos()`; [server.rs](../../apps/server/src/server.rs) зануляет скорость нарушителей и кикает (`MSG_KICK`) по достижении `ServerConfig::max_anticheat_violations` (`5` по умолчанию, тест `dedicated_server_clamps_and_kicks_repeated_anticheat_violations`).
  - **Undo-бюджет `SetTerrain3D`, явные реэкспорты и гигиена lint:** [ops.rs](../../crates/luxury-scene/src/gateway/ops.rs) учитывает память `TerrainDocument` в `undo_bytes()` (+ тест `set_terrain3d_undo_bytes_respects_max_undo_bytes_budget`); убраны все `pub use *` в `luxury-scene` ([lib.rs](../../crates/luxury-scene/src/lib.rs), [document/mod.rs](../../crates/luxury-scene/src/document/mod.rs), [gateway/mod.rs](../../crates/luxury-scene/src/gateway/mod.rs)); исправлены `clippy::cast_lossless` и лишние `#[allow(dead_code)]` в [world_tools.rs](../../apps/editor/src/world_tools.rs).
  - **Проверки после правок:** строгий production `clippy --workspace --lib --bins -- -D clippy::unwrap_used -D clippy::suspicious -D clippy::perf -D clippy::cast_lossless` — **0 предупреждений**; `./tools/build.ps1 -Action verify` (все **12** крейтов + `luxury-headless`) — **PASS** (`luxury-assets` `18/18`, `luxury-runtime` `112/112`, `luxury-scene` `51+12+2+1`, `luxury-net` `8/8`, `luxury-server` `4/4`, `luxury-mcp` `32/32`, `luxury-editor` `20/20`, `luxury-render` `41/41`); реальные GPU-тесты `openworld_gpu` (**Vulkan** & **DX12**: `56` RGB buckets, `17.58 MiB` VRAM, `2.46s`) и `luxury-render -- --ignored` (**12/12 PASS** на Vulkan `14.90s` и DX12 `18.12s`). `target/` = `8.394 GiB` (`< 12 GiB` stop).

- **AAA Waves 7–9 (Live Foliage + Day/Night `F6` + `--quality` + `AiWorld3D`/`DecalRing3D` + Occluded Audio + `SetTerrain3D`/Sculpt UI + Live UDP `NetClient3D`/`--connect` + Open-World Ultra GPU + Full Release Bundle с `luxury-server`):**
  - **`luxury-runtime` ([world_draw.rs](../../crates/luxury-runtime/src/world_draw.rs), [ai_world.rs](../../crates/luxury-runtime/src/ai_world.rs), [decals.rs](../../crates/luxury-runtime/src/decals.rs), [play3d.rs](../../crates/luxury-runtime/src/play3d.rs)):** добавлены `build_foliage_draw_data` (+ динамические сферы пригибания травы), `AiWorld3D` (`ChunkedNavMesh` + perception + `BtNode` + ORCA crowd), `DecalRing3D` поверхностные декали при ударах и `set_day_night_cycle`/`advance_time_of_day`.
  - **`luxury-scene` & `luxury-editor` ([types.rs](../../crates/luxury-scene/src/gateway/types.rs), [ops.rs](../../crates/luxury-scene/src/gateway/ops.rs), [world_tools.rs](../../apps/editor/src/world_tools.rs), [ui_panels.rs](../../apps/editor/src/ui_panels.rs), [frame3d.rs](../../apps/editor/src/window/frame3d.rs)):** транзакционная операция `Operation::SetTerrain3D(Option<Box<TerrainDocument>>)` с Undo/Redo, интерактивный World Tools UI (`WorldBrushState`: `Apply Brush`, `Paint Splat`, `Carve Road`, `Scatter Foliage`), плюс живая передача `foliage` в viewport редактора.
  - **`luxury-net`, `luxury-server` & `luxury-player` ([protocol.rs](../../crates/luxury-net/src/protocol.rs), [client.rs](../../crates/luxury-net/src/client.rs), [server.rs](../../apps/server/src/server.rs), [cli.rs](../../apps/player/src/cli.rs), [app.rs](../../apps/player/src/app.rs), [app_3d.rs](../../apps/player/src/app_3d.rs), [audio.rs](../../apps/player/src/audio.rs)):** общий проводной протокол (`MSG_*`, `encode_welcome`/`decode_welcome`, `encode_input`/`decode_input`) и `NetClient3D` подключены к `DedicatedServer` и к `luxury-player --connect <host:port>` (рендер интерполированных удалённых игроков), а также добавлены `--quality standard|cinematic|ultra`, `F6` (шаг дня/ночи +2 ч) и стеновая окклюзия `SpatialAudioEngine2` (`sync_emitters_3d_occluded`).
  - **Open-World GPU & Проверки AAA Waves 7–9 (после финальных правок):**
    - `cargo fmt --all -- --check` + `./tools/build.ps1 -Action verify` (все **12** крейтов: `luxury-core` `21/21`, `luxury-runtime` `111/111`, `luxury-scene` `50+12+2+1`, `luxury-net` `8/8`, `luxury-server` `3/3`, `luxury-mcp` `32/32`, `luxury-editor` `20/20` + `3` GPU/`1` stdio ignored, `luxury-player` `22+12+12+...` unit/CLI/stdio + `openworld_gpu` CPU, `luxury-render` `41/41` + `12` GPU ignored, `luxury-assets` `17/17`, `game-sdk-template` `1/1`, `luxury-headless` smoke) **PASS**.
    - [openworld_gpu.rs](../../apps/player/tests/openworld_gpu.rs) (`1280×720` `RenderQuality::ultra()` 3 кадра подряд: Terrain + Foliage + Water + Day/Night Sky + Volumetric Fog + TAA/RCAS): **PASS** на **Vulkan** и **DX12** (`54` RGB buckets, `54 212` lit samples, `1.66s`); `luxury-render -- --ignored` GPU **`12/12` PASS** на **Vulkan** (`9.81s`) и **DX12** (`11.89s`); `./tools/run-3d-suite.ps1 -Backend both -NoVideo -IncludeExtraGpuSuites` **PASS** на **Vulkan** и **DX12** (`polygon3d_gpu` `10/10`, `suite3d_gpu` `12/12`, `scene3d_mesh_playable_gpu` `10/10`, `luxury-editor` GPU `3/3`, `mcp_write_stdio` `1/1`).
    - `luxury-server -- --smoke-ticks 20` **PASS**; обновлён [test-package.ps1](../../tools/test-package.ps1) для `luxury-server.exe` + `symbols/luxury_server.pdb`; `package-player.ps1 -IncludeSymbols -IncludeWalk3D -IncludeEditor -IncludeServer -IncludeNotices` + `test-archive.ps1` **PASS** (`dev-70cd6cecbc504fc585b0bf76419aa6a0.zip`, `31 331 575` байт, `extracted=95 203 734` байт, включая `luxury-server.exe` `870 912` Б и `symbols\luxury_server.pdb` `5 468 160` Б). Все изменённые/новые production `.rs` файлы `<= 953` строк; `target/` = `8.209 GiB` (`< 12 GiB` stop).

- **AAA Wave 6 (Live Open-World Terrain/Water Rendering + MCP 2.0 Audit Tools + Player Profiler/F9 + Editor World Viewport + Boy Scout De-monolith):**
  - **`luxury-runtime` ([world_draw.rs](../../crates/luxury-runtime/src/world_draw.rs), [play3d.rs](../../crates/luxury-runtime/src/play3d.rs), [world3d/mod.rs](../../crates/luxury-runtime/src/world3d/mod.rs)):** `World3D::water_time_secs()`, общий конвертер `build_terrain_draw_data` (CDLOD) + `build_water_draw_data`, живая передача `terrain`/`water` через `PlayFrame3D`.
  - **`luxury-mcp` ([audit_handlers.rs](../../crates/luxury-mcp/src/host/audit_handlers.rs), [audit_schemas.rs](../../crates/luxury-mcp/src/tools/audit_schemas.rs), [jobs_schemas.rs](../../crates/luxury-mcp/src/tools/jobs_schemas.rs), [SPEC.md](../mcp/SPEC.md)):** декомпозиция `schemas.rs` (`880` строк) и 3 новых read-only MCP-инструмента (`scene.audit`, `terrain.sample_height`, `playtest.audit`).
  - **`luxury-player` & `luxury-editor` ([app_3d.rs](../../apps/player/src/app_3d.rs), [app.rs](../../apps/player/src/app.rs), [frame3d.rs](../../apps/editor/src/window/frame3d.rs), [ui_panels.rs](../../apps/editor/src/ui_panels.rs), [ui_harness.rs](../../apps/editor/src/ui_harness.rs)):** разгружены `app.rs` (`845` строк) и `ui.rs` (`940` строк); в `warmup_3d`/`render_3d` и редакторный `SurfaceFrame3D` подключены живые `terrain`/`water`, в player встроены `ProfilerTimeline` (`player.cpu_3d`, `player.render_3d`) и экспорт `luxury_trace.json` по `F9`, а в UI редактора — живой `Budget` аудит и кнопка `Snap Selected to Terrain`.
  - **Проверки AAA Wave 6 (после финальных правок):** все изменённые `.rs` файлы `<= 983` строк; `python tools/generate_openworld4k.py` + `luxury-player --validate-project` (`schema=11`) **PASS**; `./tools/build.ps1 -Action verify` **PASS** (все **12** крейтов: `luxury-core` `21/21`, `luxury-runtime` `109/109`, `luxury-mcp` `32/32`, `luxury-editor` `19/19` + `3` GPU/`1` stdio ignored, `luxury-player` `22+12+12+...` unit/CLI/stdio PASS, `luxury-server` `2/2`, `luxury-assets` `17/17`, `luxury-scene` `49+12+2+1`, `luxury-net` `7/7`, `luxury-render` `41/41` + `12` GPU ignored, `game-sdk-template` `1/1`, `luxury-headless` smoke). После разрешённой очистки кэша `target/` = `3.891 GiB` (`< 12 GiB`).

- **AAA Wave 5 (Audio 2.0 + Chunked NavMesh/ORCA/AI + Data-Driven Runtime UI + AAA Editor/MCP 2.0 + Profiler/Crash + `openworld4k` 100-Client Soak):**
  - **`luxury-core` ([profiler.rs](../../crates/luxury-core/src/profiler.rs), [crash.rs](../../crates/luxury-core/src/crash.rs)):** `ProfilerTimeline` с экспортом Chrome Tracing / Perfetto JSON + `MemorySnapshot`, а также `CrashEventRing`, `redact_pii`, `format_crash_report` и `write_crash_minidump`.
  - **`luxury-runtime` ([audio2.rs](../../crates/luxury-runtime/src/audio2.rs), [nav/](../../crates/luxury-runtime/src/nav/mod.rs), [ui/](../../crates/luxury-runtime/src/ui/mod.rs)):** `SpatialAudioEngine2` (амортизированная `World3D::raycast` окклюзия + LPF, Доплер, `ReverbZone3D`, шины, Voice Priority Limiter), `ChunkedNavMesh` (`64×64 м` вокселизация + `OffMeshLink`, A* + string-pulling, ORCA crowd, perception + `BtNode`), а также Runtime UI (`compute_flex_layout`, `compute_grid_layout`, `compute_nine_slice`, `FocusNavigator`, `InventoryGrid`, `RadialWheel`, `ScrollListState`, `world_to_screen`/`minimap_project`, `LocalizationTable`).
  - **`luxury-mcp`, `luxury-editor`, `luxury-server`, утилиты ([audit.rs](../../crates/luxury-mcp/src/audit.rs), [world_tools.rs](../../apps/editor/src/world_tools.rs), [server.rs](../../apps/server/src/server.rs), [generate_openworld4k.py](../../tools/generate_openworld4k.py)):** MCP аудит бюджетов/террейна/waypoint-бот (`audit.rs`), AAA-инструменты редактора для скульпта, splat-слоёв, фолиажа и Catmull-Rom сплайнов (`world_tools.rs`), флаг `-IncludeServer` в [package-player.ps1](../../tools/package-player.ps1), генератор Schema 11 `4096×4096 м` мира и тест `openworld4k_100_clients_nav_audio_profiler_soak`.
  - **Проверки AAA Wave 5 (после финальных правок):** `./tools/build.ps1 -Action verify` **PASS** (все **12** крейтов: `luxury-core` `21/21`, `luxury-runtime` `108/108`, `luxury-mcp` `31/31`, `luxury-editor` `18/18` + `3` GPU/`1` stdio ignored, `luxury-server` `2/2`, `luxury-assets` `17/17`, `luxury-scene` `49+12+2+1`, `luxury-net` `7/7`, `luxury-headless` smoke), `luxury-server -- --smoke-ticks 20` **PASS**, генератор `generate_openworld4k.py` **PASS**. Все `.rs` файлы Wave 5 `<= 706` строк; `target/` = `11.757 GiB` (`< 12 GiB`).

- **AAA Wave 4 (Networking, Dedicated Server, Prediction/Lag-Comp, Persistence, Anti-Cheat, `.luxpak`, Prefabs, Hot Reload — [ADR-024](../../docs/architecture/ADR.md), [ADR-025](../../docs/architecture/ADR.md)):**
  - **`luxury-net` & `luxury-server` ([lib.rs](../../crates/luxury-net/src/lib.rs), [server.rs](../../apps/server/src/server.rs)):** workspace расширен до **12 крейтов** без внешних зависимостей и при `unsafe_code = "forbid"`: `bitstream.rs` (varints, `i24` cell-pos, `Smallest-3` quats), `transport.rs` (`UdpTransport`, `ReliableEndpoint`, `Sha256` MAC, `NetworkConditionSimulator` `200/200` при `20%` потерь), `replication.rs` (`SpatialAoiGrid` + `ClientDeltaBaseline` для `100` игроков / `5000` объектов `< 30 KB/s`), `prediction.rs` (`128`-tick `InputHistory`, reconciliation, `EntityInterpolator`, `HitboxHistory` `<= 250 ms`), `persistence.rs` (фоновый `AsyncCheckpointSaver` + `.bak`), `anticheat.rs` (`Speedhack`/`Flyhack`/`Noclip`/`LoS`), и чистый headless-бинарник `apps/server` (`luxury-server`).
  - **`luxury-assets`, `luxury-scene`, `luxury-runtime` ([mesh_opt.rs](../../crates/luxury-assets/src/mesh_opt.rs), [luxpak.rs](../../crates/luxury-assets/src/luxpak.rs), [prefab.rs](../../crates/luxury-scene/src/prefab.rs), [hot_reload.rs](../../crates/luxury-runtime/src/hot_reload.rs)):** оптимизатор вершинного кэша (`ACMR < 1.2`) + `LOD1..LOD3` + `f16`/`i16` oct-normals, `LUXPAK01` (`4 KiB` выравнивание, LZ77 + SHA-256 + защита от decompression bomb), `PrefabDocument`/`PrefabFieldOverride` с live-пропагацией и транзакционный `DebouncedWatcher` / `HotReloadRegistry`.
  - **Проверки AAA Wave 4:** `./tools/build.ps1 -Action verify` **PASS** (все **12** крейтов: `luxury-assets` `17/17`, `luxury-scene` `49+12+2+1`, `luxury-runtime` `103/103`, `luxury-net` `7/7`, `luxury-server` `1/1`, `luxury-core` `19/19`, `luxury-render` `41/41`, `luxury-headless` smoke) и `luxury-server -- --smoke-ticks 20` **PASS**. `target/` = `11.524 GiB` (`< 12 GiB`).

- **AAA Wave 3 (Physics 3.0 + Volumetrics/Atmosphere/TAA-RCAS + Animation 2.0):**
  - **`luxury-assets` & `luxury-scene` ([compress.rs](../../crates/luxury-assets/src/gltf/compress.rs), [gltf/mod.rs](../../crates/luxury-assets/src/gltf/mod.rs), [cook.rs](../../crates/luxury-scene/src/cook.rs)):** добавлены `Interpolation::{Linear, Step, CubicSpline}`, O(1) `Channel::sample_with_cursor`, `Smallest-3` `i16` квантование кватернионов (`CompressedQuat16`, `CompressedClip`) и обновлён `LUXCOOK1` до `FORMAT_VERSION = 3`.
  - **`luxury-runtime` ([compound.rs](../../crates/luxury-runtime/src/world3d/compound.rs), [joints.rs](../../crates/luxury-runtime/src/world3d/joints.rs), [ragdoll.rs](../../crates/luxury-runtime/src/world3d/ragdoll.rs), [ballistics.rs](../../crates/luxury-runtime/src/world3d/ballistics.rs), [vehicle.rs](../../crates/luxury-runtime/src/world3d/vehicle.rs), [character_moves.rs](../../crates/luxury-runtime/src/world3d/character_moves.rs), [anim/](../../crates/luxury-runtime/src/anim/mod.rs)):** `CompoundCollider`, 6-DOF `Joint3D` + разрушаемый `StructuralGraph`, `RagdollInstance`, SI `BallisticSystem` (ветер/пробитие/рикошет), multi-wheel `VehicleController3D`, Character Controller 2.0 (`Stand`/`Crouch`/`Prone`, `Vault`, `Swim`, `LadderVolume3D`), `AnimGraph` (state machine + `AnimEvent`), `BlendSpace1D`/`2D`, `BoneMask`/аддитивные слои и аналитический IK (`solve_two_bone_ik`, `solve_terrain_foot_ik`, `solve_look_at_chain`, `solve_two_hand_grip_ik`).
  - **`luxury-render` ([atmosphere.rs](../../crates/luxury-render/src/atmosphere.rs), [volumetric_fog.rs](../../crates/luxury-render/src/volumetric_fog.rs), [taa.rs](../../crates/luxury-render/src/taa.rs), [skybox.wgsl](../../crates/luxury-render/src/skybox.wgsl), [post.wgsl](../../crates/luxury-render/src/post.wgsl)):** цикл дня/ночи (`DayNightParams`/`evaluate_day_night_sky`) с 2.5D FBM-облаками и звёздным небом, **Froxel `80×45×32` Volumetric Fog + световые лучи (CSM + локальный свет)**, **Halton(2,3) Motion-Reprojected TAA + YCoCg 3×3 clamp + `AutoExposureState`**, **RCAS резкость**, и `RenderQuality::ultra()`.
  - **Проверки AAA Wave 3 (после финальных правок):** `./tools/build.ps1 -Action verify` **PASS** (все 10 крейтов, `luxury-assets` `15/15`, `luxury-scene` `48+12+2+1`, `luxury-render` `41/41`, `luxury-runtime` `102/102`, `luxury-headless` smoke); `luxury-render -- --ignored` GPU **`12/12` PASS** на **Vulkan** (`10.00s`) и **DX12** (`12.00s`); `./tools/run-3d-suite.ps1 -Backend both -NoVideo -IncludeExtraGpuSuites` **PASS** на **Vulkan** (`polygon3d_gpu` `10/10` w/ `p01` `76.8 FPS`, `suite3d_gpu` `12/12` w/ `s11` `248.8 FPS`, `scene3d_mesh_playable_gpu` `10/10`, `luxury-editor` `3/3`, `mcp_write_stdio` `1/1`) и **DX12** (`polygon3d_gpu` `10/10` w/ `p01` `54.7 FPS`, `suite3d_gpu` `12/12` w/ `s11` `153.9 FPS`, `scene3d_mesh_playable_gpu` `10/10`, `luxury-editor` `3/3`). `target/` = `10.452 GiB` (`< 12 GiB`).

- **AAA Wave 1 (Core DAG, GPU Memory/Graph/Culling/Clustered/4-CSM, BVH & Parallel Physics Islands):**
  - **`luxury-core` ([task_graph.rs](../../crates/luxury-core/src/task_graph.rs), [memory.rs](../../crates/luxury-core/src/memory.rs)):** DAG `TaskGraph` с автоматическим выводом read/write hazard рёбер, проверкой циклов (Kahn) и multi-worker исполнителем поверх `jobs.rs`; Data-Oriented `SlotArena<T>`, `ByteArena`, `ScratchPool<T>` без пер-кадровых heap-аллокаций.
  - **`luxury-render` ([allocator.rs](../../crates/luxury-render/src/allocator.rs), [graph/](../../crates/luxury-render/src/graph/mod.rs), [clustered.rs](../../crates/luxury-render/src/clustered.rs), [culling.rs](../../crates/luxury-render/src/culling.rs), [shadow.rs](../../crates/luxury-render/src/shadow.rs)):** GPU Mega-Buffer `GpuBufferArena` + `SubAllocator` + отложенное освобождение (`+3` кадра) и LRU `VramBudgetGovernor` (`512 MiB` бюджет); `RenderGraph` с отсечением мёртвых проходов и aliasing текстур; неблокирующий 3-слотовый `GpuTimestampProfiler` (`TIMESTAMP_QUERY`); **Clustered Forward+** (`16×9×24 = 3,456` 3D froxels, до `1,024` локальных источников); **GPU 6-plane Frustum + Hi-Z Occlusion Culling + `draw_indexed_indirect`** (`OccluderPreZ`, `R32Float` мип-пирамида, асинхронный `CullingStats`); **4-Cascade CSM** (`0..16..60..200..700m`, world-space texel snapping, амортизация дальних каскадов 2/3) + **Screen-Space Contact Shadows** в [ssao.wgsl](../../crates/luxury-render/src/ssao.wgsl) + [mesh.wgsl](../../crates/luxury-render/src/mesh.wgsl). Все файлы в рамках анти-монолитного бюджета (`mesh.rs` 780, `shadow.rs` 310, `culling.rs` 757, `cache/` ≤ 897).
  - **`luxury-runtime` ([bvh.rs](../../crates/luxury-runtime/src/world3d/bvh.rs), [islands.rs](../../crates/luxury-runtime/src/world3d/islands.rs), [solver.rs](../../crates/luxury-runtime/src/world3d/solver.rs), [lights.rs](../../crates/luxury-runtime/src/scene3d_meshes/lights.rs)):** динамический SAH `DynamicBvh` + битовые `CollisionFilter` слои/маски + `World3D::sphere_cast`; Union-Find `build_contact_islands` и параллельный PGS решатель островов через `parallel_scope_map`; инкрементальный `SpatialIndex` и 4-каскадный `fit_instance_shadow_cascades`.
  - **Проверки AAA Wave 1 (после финальных правок):** `./tools/build.ps1 -Action verify` **PASS** (`fmt --check`, `check --workspace --all-targets`, `clippy -D warnings`, `luxury-core` `19/19`, `luxury-render` `35/35`, `luxury-runtime` `88/88`, `luxury-headless` smoke); `luxury-render -- --ignored` GPU (`7/7` PASS на **Vulkan** и **DX12**, включая `clustered_forward_plus_300_lights_on_gpu` и `hiz_occlusion_culling_drops_5000_hidden_meshes_on_gpu` со статистикой `submitted=5001, occluder=1, surviving=1, culled=5000`); `./tools/run-3d-suite.ps1 -Backend both -NoVideo -IncludeExtraGpuSuites` **PASS** на **Vulkan** (`polygon3d_gpu` `10/10` w/ `p01` `70.6 FPS`, `suite3d_gpu` `12/12` w/ `s11` `235.9 FPS`, `scene3d_mesh_playable_gpu` `10/10`, `luxury-editor` `3/3`, `mcp_write_stdio` `1/1`) и **DX12** (`polygon3d_gpu` `10/10` w/ `p01` `54.5 FPS`, `suite3d_gpu` `12/12` w/ `s11` `133.5 FPS`, `scene3d_mesh_playable_gpu` `10/10`, `luxury-editor` `3/3`). `target/` = `10.377 GiB` (`< 12 GiB`).

- **Архитектурный курс ([ADR-022](../../docs/architecture/ADR.md), [ADR-023](../../docs/architecture/ADR.md)):** Windows x64 (`Vulkan > DX12`), **3D-only 1.0** (`2D` фундамент сохранён как non-gating), `unsafe_code = "forbid"`, workspace из **10 крейтов** (`luxury-core`, `luxury-assets`, `luxury-scene`, `luxury-render`, `luxury-runtime`, `luxury-mcp`, `luxury-player`, `luxury-editor`, `luxury-headless`, `game-sdk-template`).
- **Реализованные фазы (Phases 0–5):**
  - **Phase 0:** декомпозиция монолитов (включая `luxury-assets/src/gltf/{mod,schema,parse,mesh}.rs`, `luxury-render/src/cache/`, `luxury-runtime/src/{world3d,world2d,scene3d_meshes}/`, `luxury-scene/src/{document,gateway}/`, `luxury-mcp/src/{host,tools}/`, `apps/editor/src/window/`).
  - **Phase 1:** Schema 7 (`rotation_xyzw`, `scale`, `ColliderShape3D::{Box,Capsule,Sphere}`), OBB 15-axis SAT + Capsule/Sphere узкая фаза и `raycast`, автоподъём ступеней (`0.42 m`), проходимые склоны (`46°`), coyote/jump-buffer, `OrbitCamera3D` с occlusion pull-in, 3D гизмы `Translate`/`Rotate`/`Scale` (`W`/`E`/`R`) и Inspector в `luxury-editor`.
  - **Phase 2:** Schema 8 (`Mover3DDocument`, `active`, `tags`, `TriggerKind::{Goal,Hazard,Interactive,Zone}`, `TriggerActionDocument`), runtime `gameplay3d.rs`, платформа-подвоз (`carry`), `[E]` interact, `GameHooks3D`, паритет MCP схем.
  - **Phase 3:** чистый Rust `.wav` декодер (`luxury-assets::wav`) + Kira `Sfx`/`AmbientMusic` sub-tracks и 3D emitter микс (`apps/player/src/audio.rs`); Schema 9 (`SceneLight3DDocument` Point/Spot, `Atmosphere3DDocument`, `AudioEmitter3DDocument`, `ParticleEmitter3DDocument`), GPU instanced billboard particles (`particles.wgsl`), кастомный skybox и exponential height fog (`skybox.wgsl` + `mesh.wgsl`).
  - **Phase 4 (`luxury-editor`):** свободная fly-камера (`RMB + WASD/QE`), орбита (`Alt+LMB`, `MouseWheel`), фокус (`F`), debug-визуализаторы (`F3`), Asset Browser (`.gltf` `+ Place`, `.wav`), `Duplicate [Ctrl+D]`, `GridSnap`, `New Empty 3D Project` и `Export Standalone ZIP`.
  - **Phase 5 (`luxury-player` & SDK):** TrueType атлас на `skrifa` + `Hack-Regular.ttf` (`font_atlas.rs`), декларативный набор виджетов (`ui_widgets.rs`), `F1` Profiler Overlay и `F3` Debug Bounds в player, внешний шаблон [examples/game_sdk_template](../../examples/game_sdk_template/src/main.rs) на базе `GameHooks3D`.
- **Проверенные прогоны (2026-12-07):**
  - `./tools/build.ps1 -Action verify`: **PASS** (`fmt`, `check --all-targets`, `clippy -D warnings`, все тесты 10 крейтов + `luxury-headless` smoke).
  - `./tools/run-3d-suite.ps1 -Backend both -IncludeExtraGpuSuites` (`captures/suite3d-20261207-151542/report.md`, исторический артефакт удалён): **PASS** на **Vulkan** и **DX12** (`polygon3d_gpu` 10/10, `suite3d_gpu` 12/12, `scene3d_mesh_playable_gpu` 10/10, `luxury-editor` GPU 3/3, `mcp_write_stdio` 1/1), `hud_scaling_gpu` **PASS** (Vulkan & DX12), `luxury-editor --smoke` **PASS** (Vulkan & DX12).
  - **2000-frame `--release` windowed soak** (`samples/polygon3d-project`, `1280×720`, `Vulkan Immediate`, `4× MSAA`): **PASS** (`wall_avg_ms=1.30`, **`771.2 FPS` avg**, **`507.3 FPS` 1% low**, `cpu_avg_ms=0.35`, `render_avg_ms=0.89`, `dropped_ms=0.000`).
  - **Windows release ZIP & soak:** `package-player.ps1` + `test-archive.ps1` (`dev-c3e35b1ea1774818ae7ad4bfe126c07d.zip`, `27 942 237` байт, SHA256-манифест и отказы на подмену файлов) + `soak-headless.ps1` (`20` циклов Collect + Walk3D) **PASS**. `target/` = `9.630 GiB` (`< 12 GiB` stop).
- **Оставшиеся внешние (не кодовые) гейты 1.0:** ручная 15/30-минутная сессия с проверкой экранного диктора Windows, онлайн `cargo-audit` и подпись/выбор лицензии издателя.

### Реальная земная 3D-физика и коллизия в единицах СИ (2026-12-07)

- **Модульная архитектура `world3d/` ([world3d/mod.rs](../../crates/luxury-runtime/src/world3d/mod.rs)):** монолит `physics.rs` удалён; выделены [earth.rs](../../crates/luxury-runtime/src/world3d/earth.rs) ($g = 9.80665\,\text{м/с}^2$, $\rho_{\text{air}} = 1.225\,\text{кг/м}^3$, квадратичное сопротивление воздуха), [materials.rs](../../crates/luxury-runtime/src/world3d/materials.rs) (`Material3D`: `CONCRETE`, `WOOD`, `STEEL`, `RUBBER`, `ICE`, `SOIL`, `CHARACTER`, закон Кулона $\mu_s \ge \mu_k$), [body.rs](../../crates/luxury-runtime/src/world3d/body.rs) (`position` + `rotation` как единый источник правды и аналитические тензоры инерции), [obb.rs](../../crates/luxury-runtime/src/world3d/obb.rs), [collision.rs](../../crates/luxury-runtime/src/world3d/collision.rs) (Sweep-and-Prune broadphase, `ContactManifold` с Sutherland-Hodgman отсечением для `Box`/OBB и фильтром плоских швов, CCD/TOI через Conservative Advancement), [solver.rs](../../crates/luxury-runtime/src/world3d/solver.rs) (2-substep Symmetric PGS 6-DOF солвер с warm-starting, split-impulse коррекцией и sleeping), [character.rs](../../crates/luxury-runtime/src/world3d/character.rs) (`~75 кг`, сцепление от $\mu$, инерция на платформах, импульсное толкание), [physics_tests.rs](../../crates/luxury-runtime/src/world3d/physics_tests.rs).
- **Проверки:** `fmt --check`, `check --workspace --all-targets`, `clippy --workspace --all-targets -- -D warnings`, `luxury-headless` **PASS**; `world3d::physics_tests` **7/7 PASS**; Vulkan GPU `cube3d_rules_gpu` **2/2 PASS**, `suite3d_gpu` **14/14 PASS** (12 GPU + 2 CPU), `scene3d_mesh_playable_gpu` **9/10 PASS**. Несколько legacy-тестов, завязанных на мгновенный аркадный разгон/остановку, безмассовое толкание, нулевой зазор `Aabb3::overlaps` или прежнюю высоту прыжка (`JUMP_SPEED = 5.0` → `4.25`), зафиксированы явно без ослабления ассертов; `target/` = `9,764 GiB`.

---

## Исторический журнал: M1–M3 (архивная хроника от 2026-11-21)

Выполнены M1 native surface и Windows standalone dev-package срезы: окно + clear/present + resize на winit/wgpu, bounded smoke, release ZIP с внешним asset. M2-06 добавил read-only MCP stdio host. M3-01 добавил CPU runtime foundation на hecs и painter-order sprite extraction, которую использует `--project` presentation; M3-02 добавил CPU fixed-step `RuntimeRunner` и velocity tick; M3-05 подключил runner, keyboard sampling и camera/sprite update к native window loop; M3-06 добавил scene schema 3 AABB collider и CPU collision foundation для authored player; M3-07 добавил scene schema 4 goal/hazard triggers, win/lose/restart и CPU `--simulate-game`; M3-08 добавил `GameHud` snapshot, `PlayHud` с derived elapsed, pause (`P`)/restart (`R`) controls и остановку ticks без catch-up; M3-09 подключил `kira =0.12.6` (`cpal`, без audio-кодеков) с generated 48 kHz mono cues (`Goal`/`Won`/`Lost`), non-fatal no-device fallback и mute (`M`), проверено `MockBackend`-тестами; M3-10 добавил экранный 5×7 bitmap HUD (`GOALS`, `TIME`, controls hint и баннеры `PAUSED`/`YOU WIN`/`GAME OVER`) через `OverlayScene`/`OverlayQuad` в `luxury-render`. GPU path и реальный audio output в текущей среде не исполнялись. Это **не реализация готового движка 1.0**.



M0: completed — документация согласована, bootstrap и локальные проверки пройдены. Это закрытие foundation/planning gate, не игрового runtime. M1: in progress (Windows GPU + release packaging проверены; Linux и часть lifecycle остаются). M2: in progress (versioned documents/headless inspection + static sprite presentation + read-only MCP reads + measured ECS choice; GPU acceptance/full MCP впереди). M3: in progress (CPU runtime, gameplay rules, generated Kira cues и screen-space HUD overlay реализованы и проверены на CPU; GPU/audio/15-min playable acceptance и camera follow-offset ещё впереди). M4–M9: planned. License choice и reference GPU matrix требуют отдельного решения/измерений перед выпуском; это не повод подменять их выдуманными фактами.



## Реализовано



- Rust workspace: luxury-core, luxury-headless, luxury-render, luxury-player, luxury-scene, luxury-mcp, luxury-runtime; pinned toolchain 1.99.0, edition 2024. Scene добавляет serde/serde_json/uuid и capability filesystem (`cap-std`/`cap-fs-ext`); MCP — `rmcp 3.11.0`/tokio; runtime — `hecs 0.11.2`/glam; core по-прежнему std-only.

- Versioned authoring project/scene DTO: persistent UUID, local transforms, parent graph, sprite asset references, strict bounded JSON + validation + in-memory round-trip. Read-only `--validate-project` без GPU. M3-01 добавляет CPU ECS projection, но gameplay runtime, cooked imports или MCP mutations отсутствуют; [формат и ограничения](../dev/PROJECT_FORMAT.md).

- Native player: ApplicationHandler lifecycle, zero/occluded pause, resize, Escape/close, явный backend, stderr diagnostics. Surface loss recreation; GPU fatal callback возвращает ошибку, не silently successful frame. Добавлен embedded WGSL static sprite pipeline; M3-05 добавил CPU tick loop, keyboard sampling и dynamic vertex-stream update без перезагрузки текстур. GPU path и game rules ещё не проверены.

- CPU runtime foundation: `luxury-runtime` 0.1 проецирует повторно валидированную scene в приватный `hecs 0.11.2` world, сохраняет persistent UUID ↔ transient Entity mapping, parent hierarchy и пересчитывает world matrices итеративно; `set_local_transform` валидирует prospective matrices и коммитит без частичной мутации. `sprite_instances()` отдаёт painter-order world quads; native `--project` presentation использует их, а `luxury-scene` только декодирует textures. M3-02 добавляет CPU-only fixed-step `RuntimeRunner` и velocity-интеграцию; M3-03 — input snapshot/controller и active 2D camera view плюс renderer camera uniform; M3-04 — scene schema 2 authored gameplay (player/move_speed/camera), runtime controller+active-camera проводку и CPU `--simulate-project` harness; M3-05 — native window loop с `RuntimeRunner`, WASD/стрелками, per-frame `SpriteCamera` и переписыванием bounded vertex stream; M3-06 — scene schema 3 optional AABB collider, hierarchy-aware bounds/overlap queries и stop/slide/no-tunnel разрешение authored player против статических colliders; M3-07 — scene schema 4 goal/hazard triggers с win/lose/restart, terminal freeze и CPU `--simulate-game`; M3-08 — `GameHud`/`PlayHud` data model, pause/restart controls и session stop clock без catch-up. GPU window path не проверен; camera follow-offset, audio, rendered HUD/pause UI и полноценные gameplay systems отсутствуют.

- Bounded GPU smoke: 20s event-loop deadline и 30s host process timeout; минимум 8 presented frames, native resize 800×450, synthetic zero-size guard/restore.

- FixedClock: bounded fixed steps, interpolation, dropped time, reset, invalid config handling; шесть unit tests, включая accounting в 2000 кадрах и Duration extremes.

- Headless sample: воспроизводимая последовательность frame deltas, без окна/GPU.

- Build-wrapper: before/after target accounting, warning/stop 8/12 GiB, exclusive local wrapper lock, refusal reparse points и target overrides, offline/locked Cargo.

- План/архитектура/ADR/правила, MCP v0 контракт и threat model, quality gates, инструкции сборки и contribution.

- Read-only MCP stdio host: `luxury-player --mcp-stdio --project <root>`, protocol 2025-11-25, owner lock + immutable snapshot, закрытые `host.info`/`scene.list`/`entity.get`, bounded cursor/response и process-level smoke. Write tools, assets/diagnostics/jobs, save/undo и editor host отсутствуют; [границы](../mcp/SPEC.md).

- CI definition Windows/Linux и локальные проверки build-wrapper/Markdown. Факт наличия workflow не означает запуск CI.



## Проверено локально



Среда: Windows, PowerShell 5.1.26100.9168; rustc 1.99.0 (b940084d7 2026-09-28), cargo 1.99.0 (5f94df478 2026-08-27). Git repository пока не инициализирован; commit отсутствует.



Первый прогон `./tools/build.ps1 -Action verify`:



| Проверка | Результат |

|---|---|

| cargo fmt --all -- --check | PASS |

| cargo check --offline --locked --workspace --all-targets | PASS |

| cargo clippy --offline --locked --workspace --all-targets -- -D warnings | PASS |

| cargo test --offline --locked --workspace | PASS: 6 unit tests, 0 failures |

| cargo run --offline --locked -p luxury-headless | PASS: 11 simulated ticks, bounded catch-up после 1000ms frame |

| target после verify | 10 874 218 logical bytes (~10.37 MiB), до первой сборки 0 |



Первый вызов через вложенный `pwsh` не сработал: executable отсутствует в PATH. Wrapper адаптирован для имеющегося Windows PowerShell 5.1 и успешно вызван напрямую; установка shell не выполнялась. Финальный повтор `verify` после проверки численного edge case: PASS, все 6 тестов, включая alpha < 1 для Duration::MAX. Размер target 11 038 578 bytes (~10.53 MiB).



`./tools/test-build.ps1`: PASS — остановка по размеру, невалидное package name, корректное распространение Cargo failure, отказ external target override, конфликт lock и восстановление. Намеренная ошибка «package ID did not match» является ожидаемым negative case, не сломанной сборкой.



`./tools/check-docs.ps1`: PASS — 13 Markdown документов, 182 локальные file-ссылки, 4 JSON примера. Heading anchors и доступность remote URLs скрипт не проверяет. MCP protocol end-to-end проверен process test, но docs checker этого не делает.



Согласованы вручную M2 read-only/M4 mutation MCP, M7 обязательные skin/clip/PBR/shadow, optional scripting/hot reload и editor redo против отсутствия MCP redo. Оценки сроков пересмотрены как 18–36+ месяцев для solo production-quality 1.0, не обещание исполнения.



## M1 Windows evidence — 2026-11-16



- `cargo generate-lockfile --offline`: resolved 237 external packages from existing local cache; новых downloads/install не было. wgpu 29.0.4 + winit 0.30.13 + pollster 0.4.0.

- `./tools/build.ps1 -Action verify`: PASS fmt/check/Clippy, **9 unit tests** (6 core + 2 renderer extent + 1 CLI), headless smoke 11 ticks.

- `./tools/build.ps1 -Action build -Package luxury-player`: PASS. Первоначальные check/build заняли 58.84/53.04 секунды соответственно, последняя адресная сборка 3.42 секунды; не стандартизованный benchmark.

- `./tools/smoke-player.ps1 -Backend auto`: PASS, **NVIDIA GeForce RTX 3060 / Vulkan / NVIDIA 621.14**; 8 frames, real resize 800×450, zero-size guard.

- `./tools/smoke-player.ps1 -Backend dx12`: PASS, **тот же GPU / DX12 / driver 32.0.16.2114**; те же проверки, exit 0.

- Повторные tooling regression: PASS build-wrapper negative checks; 12 Markdown / 85 local links / 4 JSON blocks. CLI `--help` exit 0; неизвестный backend отклонён до GPU init с exit 1.

- Target после финальной сборки: **783 523 152 logical bytes (~0.730 GiB)**; до M1 11 038 578 bytes. Очистка не требовалась и не выполнялась.

- Исправлены найденные проблемы: Clippy collapsible_if, Windows PowerShell 5.1 Start-Process потеря ExitCode для короткого child (wrapper переведён на owned Diagnostics.Process), Suboptimal starvation и drop старого surface до recreate.



Ограничения smoke: подтверждены submit/present и native resize, **не pixel readback**. Реальный OS minimize/restore, DPI switching, Escape/close, suspend/resume и injection device/surface loss пока не выполнялись. Linux и remote CI не запускались. Наличие error branches/unit tests не выдаётся за GPU failure-injection evidence. Полный M1 не закрыт.



## M1-02 packaging evidence — 2026-11-16



- Внешний [presentation asset](../../assets/clear-color.txt): max 256 bytes, UTF-8 version marker + четыре finite linear RGBA channels [0,1]. Missing/corrupt/oversized input не запускает окно/GPU; core не получил зависимости от filesystem/GPU.

- `./tools/build.ps1 -Action verify`: PASS, **10 unit tests**, Clippy -D warnings и headless 11 ticks. Dev GPU smoke с внешним asset: PASS, RTX3060/Vulkan.

- `./tools/build.ps1 -Action build -Package luxury-player -Profile release`: PASS, cold optimized build 1m31s; target **1 411 636 309 bytes (~1.315 GiB)**. Очистка не выполнялась.

- `./tools/package-player.ps1 -IncludeSymbols`: PASS; Windows release executable **6 302 208 bytes**, PDB **21 434 368 bytes**, отдельная symbols подпапка. ZIP + manifest находятся в локальном dist, не опубликованы. SHA-256 executable `e4a16ead5c64260d264d61a5699199a731f0aebbe12ee9d63bfb65c16d853a9c`; Cargo.lock `03f8dba3e455780097ab029f8b6ebdacfc133d9703897fcadb71a00f4b5aa44c`. Development-only, без license grant.

- ZIP распакован в свежий TEMP каталог; `./tools/test-package.ps1` повторно запустил его копию из пути с кириллицей и пробелами, unrelated CWD, PATH только Windows system directories (Rust/Cargo исключены). PASS: valid smoke/8 presented frames+resize; missing/version-corrupt/257-byte asset => exit1 с ожидаемой диагностикой **до GPU init**. Integrity/hash inventory также PASS.

- Финальный verify после документации: PASS (10 unit tests), docs checker: **12 Markdown / 92 local links / 4 JSON blocks**; target **1 411 661 522 bytes**. ZIP **8 949 996 bytes**, общий dist **36 688 341 bytes**. Build-wrapper negatives, включая запрет release profile для non-build action: PASS.

- Проверки retained copies сохраняют evidence без удаления: по **27 739 573 bytes** на smoke-copy с логами. Это не clean VM: системные VC runtime и GPU driver dev-машины доступны. Локальная упаковка пока Windows-only, no Linux ZIP permissions claims.

- Реальный Windows lifecycle run: через системную кнопку minimize зафиксированы `Resized(0,0)` и restore `Resized(960,699)`; затем Escape закрыл player с exit0, всего 2439 presented frames. Точный DPI switch и отдельный CloseRequested сценарий не проверены. GUI observation может возвращать окно на передний план, поэтому это не длительный minimized soak.

- Linux доступность проверена без установок: установлен только Rust target `x86_64-pc-windows-msvc`; Ubuntu WSL зарегистрирована, но запуск возвращает `MountDisk/HCS/ERROR_FILE_NOT_FOUND` (нет ext4.vhdx). Linux build/GPU gate остаётся **непроверенным**, WSL/config не изменялись. Можно продолжать M2 на Windows, не объявляя M1 целиком completed.



## M2-01 document/loader evidence — 2026-11-16



- `cargo generate-lockfile --offline`: **241 external packages** resolved from cache, serde1.0.229/json1.0.154/uuid1.23.1; no downloads. Exact licenses/features/MSRV записаны в [DEPENDENCIES](../architecture/DEPENDENCIES.md).

- Scene crate: manifest64KiB/scene1MiB, max256 assets/4096 entities, IDs/graph/numeric validation, portable paths, unknown/duplicate fields fail closed. 4096-parent chain проверяется в прямом и обратном array order; JSON round-trip сохраняет authoring values/IDs/order, не whitespace.

- Первый filesystem test нашёл Windows `\\?\\C:` prefix: intermediate prefix нельзя stat до root. Исправлено в shared path check, затем targeted test и весь workspace повторены. Ошибка не скрыта/не пропущена.

- `luxury-player --validate-project ./samples/sprite-project`: PASS, project `588b7ee6-836d-4730-bf26-6d6198ced761`, scene `21f8b376-5494-4b7d-8721-03d193b4d59a`, 1 entity/1 asset. PNG checker91 bytes authored stdlib generator; decode/display ещё нет.

- `./tools/build.ps1 -Action verify`: PASS, **15 unit tests + 1 integration child-process test**, headless11 ticks. Integration: Unicode/spaces project outside checkout, unrelated CWD, valid=>exit0 IDs/counts stdout; missing asset/traversal=>exit1 без content/window/GPU initialization, без output files.

- Реальный Windows junction root отвергнут с `link/reparse point` до GPU; Windows path ancestors/canonical root checks exercised. Unix symlink test добавлен с cfg(unix), **на Windows не исполнялся**, Linux evidence не заявляется. TOCTOU/hardlinks **не закрыты**; loader только для quiescent local inspection, не sandbox/MCP host.

- GPU regression: DX12/RTX3060 PASS, 8 presented+resize800×450+zero guard. Latest release ZIP остаётся историческим M1 package и **не содержит новый validator** до следующей упаковки.

- Финальный verify после дополнительных malformed JSON/deep-chain проверок: PASS, **15 unit + 1 integration test**, Clippy -D warnings; docs **13 Markdown /105 local links /4 JSON blocks**. Target **1 515 744 532 bytes (~1.412 GiB)**; source/sample малы, кэш не очищался. Временные tests directories сохраняются с ограниченными входами; naming PID+timestamp+counter предотвращает обычную коллизию повторных прогонов.



## M2-02 PNG/sprite slice — 2026-11-16



- Реализован [CPU presentation snapshot](../../crates/luxury-scene/src/presentation.rs): explicit PNG, input<=16MiB/dimensions1..2048, strict retained RGBA<=64MiB, decoder allocation limit best-effort (не total RSS bound), unique referenced textures; full iterative parent transform extraction и world finite/range guard. `image0.25.10` png-only + `glam0.30.10`; offline lock255 external packages, no downloads.

- [Sprite renderer](../../crates/luxury-render/src/sprite.rs) + embedded WGSL: sRGB RGBA8/nearest/straight-alpha, linear tint/blend, fixed ortho vertical6m + aspect preservation, painter order; bounded4096 quads/256 textures. Render без IO/scene/ECS зависимостей; no depth/atlas/culling/animation/asset generations. Player `--project <root>` готовит CPU data до окна/GPU и сохраняет data для renderer recreation. Existing no-project clear mode сохранён.

- `./tools/build.ps1 -Action verify`: PASS fmt/checkalltargets/Clippy-Dwarnings, **20 unit +1 integration test**, headless11ticks; **1 opt-in GPU pixel test ignored**, не PASS. Первый verify выявил Clippy `chunks_exact_to_as_chunks` в test, исправлено и весь verify повторён успешно.

- Реальный CLI negative process `--project` с corrupt PNG: exit1 до content/window/GPU; integration также сохраняет Unicode/unrelated-CWD/document negatives. `build -Package luxury-player`: PASS. Target после финального CPU shader/test verify **1 903 702 915 bytes (~1.773GiB)**, очистка не выполнялась. Docs13Markdown/114local links/4JSON examples: PASS.

- **GPU pixel/offscreen и native sprite smoke НЕ запускались:** пользователь играет и запретил computer use; не открывать окна, не отнимать фокус, не инициировать GPU tests до подходящего момента. Pipeline code compiled, shader проходит отдельную CPU Naga validation (без GPU), но pipeline/pixels ещё не подтверждены GPU execution. Исторические M1 clear smokes не доказывают новый sprite renderer. M2-02 пока не закрыт целиком.

- GPUI-CE предложен пользователем как UI кандидат; read-only upstream assessment записан в [ADR candidate note](../architecture/ADR.md), M4 spike включён в roadmap. Upstream custom_gpu example excludes Windows: Windows viewport sharing требуется доказать отдельно. Toolkit **не подключён**, egui baseline не заменён; runtime HUD/UI отдельный M5 gate.

- Read-only review не выявил конкретной production regression; обнаруженный test gap исправлен: будущий GPU test дополнен opaque RGB128 swatch, чтобы отличать source sRGB decode от ошибочного linear UNORM. Это test implementation, не GPU PASS. CPU Naga shader validation PASS. Initial-zero-size sprite upload теперь выбирает sRGB capability без обязательной предварительной nonzero configure; реальный lifecycle сценарий ещё требует GPU acceptance.

- Повторные `./tools/test-build.ps1` и dev player build/`--validate-project`: PASS без окна/GPU. Expected nonexistent-package Cargo error внутри wrapper negative test не является broken build.

- Read-only cache inventory: bevy_ecs/hecs source/crate/index records не найдены. Версии/features/MSRV/license/compile footprint не установлены; не добавлять выдуманную dependency или самодельный ECS. ADR-005 остаётся baseline, ближайший независимый CPU срез — immutable typed scene query snapshot. **(Историческая запись M2-03; заменено M2-07/ADR-017: spike выполнен, выбран hecs 0.11.2; production dependency добавлена позже в M3-01.)**



## M2-03 immutable metadata queries — 2026-11-16



- [SceneSnapshot](../../crates/luxury-scene/src/query.rs) принимает/revalidates editable LoadedProject DTO и владеет приватной scene: borrowed allowlisted EntityView (persistent UUID, parent, name, local transform), lookup через binary search, flat All/Roots/direct Children страницы1..200/default50. Один sorted index, исходный painter Vec сохранён. Без ECS/custom registry/reflection.

- In-process opaque cursor связан с уникальным snapshot token/filter/limit; новая загрузка даже идентичного scene ID/content возвращает CursorExpired. Нет mutable getters/Clone/reload; cursor не сериализуется, не является revision/auth/session. Invalid limit/offset/UUID/parent — typed ошибки; end offset возвращает пустой конец без continuation.

- [Player query CLI](../../apps/player/src/query_cli.rs): `--query-project ROOT [--offset N --limit N | --entity UUID]`, headless JSON `luxury-scene-query-v1`, provenance untrusted-project-data, 256KiB capped serializer envelope+newline до stdout. No partial JSON на admission overflow; OS stdout transport failure всё ещё требует client exit/JSON checks. Без source/asset paths/raw components, PNG decode, scripts, окна/GPU/files/cache. Load failures sanitized; detailed validator отдельный. Offset между разными запусками **не consistent cursor**, каждый раз reload. Это не MCP gateway/host.

- Tests: immutable owned data/исходный DTO не влияет, queries не меняют значения Scene/painter order, sorted pages всех4096 IDs ровно один раз, roots/directchildren, unknown IDs, invalid counts/offset, empty/end, cursor snapshot/filter/limit mismatch после drop, capped UTF-8/escaped JSON exact-fit/one-byte-short и envelope максимальной200-record page. Read-only review конкретных bugs не нашёл; это review, не security proof.

- [Child-process acceptance](../../apps/player/tests/query_cli.rs): Unicode/spaces path вне checkout/unrelated CWD, три страницы/lookup/end, allowlisted field sets и untrusted Unicode/quotes; corrupt-but-present PNG успешно query (decode не вызывается), script marker не изменён, все fixture relative file names/bytes равны до/после, error stdout пуст/stderr nonzero без root/raw parser content. Старый validator/corrupt presentation negative сохранён.

- Финальный `./tools/build.ps1 -Action verify`: **PASS fmt/check all targets/Clippy-Dwarnings, 27 unit +2 integration process tests, headless11 ticks**; 1 GPU pixel test ignored, не PASS. `build -Package luxury-player` + настоящие sample list/entity query + `--validate-project`: PASS без окна/GPU. Финальный docs checker: **13 Markdown/126 local links/4 JSON blocks PASS**, повторный fmt check PASS. Target **1 921 349 019 bytes (~1.789GiB)**, без очистки. Player использует уже pinned/cached serde/serde_json напрямую; offline lock остаётся255 external packages, downloads нет.

- Ограничения на момент M2-03 (owner guard появился отдельно в M2-04 ниже): нет project ownership/file-safe sandbox, ECS/play state, persistence/reload или MCP transport/grants/sessions/revisions. DTO-v1 name128 UTF-8 bytes/quaternion tolerance1e-3/scale>0 отличаются от будущих MCP schemas: явное согласование до transport, не silent clamp. Последний release ZIP исторический M1, не новый query build. GPU/Linux gates остались открытыми.



## M2-04 cooperative owner lock — 2026-11-16



- [ProjectOwner](../../crates/luxury-scene/src/owner.rs): std-only exclusive `File::try_lock` до чтения документов; Windows retained root directory + persistent regular sentinel `.luxury-owner.lock`, OPEN_REPARSE_POINT/no-share-delete. Только WouldBlock → typed Busy, I/O отдельно, no unlocked fallback/takeover. Contents/PID/mtime не авторитетны; no truncate/delete. Guard не Clone/не раскрывает handles; returned immutable snapshot не удерживает guard, future host обязан держать owner lifetime. Core/lockfile/dependency count не менялись.

- [Momentary CLI](../../apps/player/src/main.rs) `--check-owner ROOT`: acquire→metadata load→IDs/count→release при возврате. Не owner daemon, не promise next invocation succeeds, **не** read-only: может создать sentinel. Busy/load/I/O ошибки nonzero, stdout пуст, stderr sanitized; никакого PNG decode/scripts/window/GPU. Existing query/validator remain independent quiescent inspection.

- [OS/process tests](../../crates/luxury-scene/tests/owner_lock.rs): second process + same-process independent handles, dot/case alias Busy, Busy раньше corrupt scene parse, separate copied root/same GUID independent, normal EOF/drop/kill+wait release, fresh acquire пока созданный при live handles child всё ещё жив (не inherited lock), root/sentinel rename denied, stale sentinel byte preservation, invalid roots/directory sentinel/load-failure release. READY после lock+snapshot, RAII cleanup каждого Child, parent8s readiness deadline и helper15s post-READY holding deadline. Первое выполнение обнаружило BrokenPipe в test harness после закрытия READY-reader; исправлено drain до EOF, последующие тесты PASS — не скрытый flaky PASS.

- [Junction negatives](../../crates/luxury-scene/tests/owner_reparse.rs): Windows builtin mklink /J на собственных TEMP fixtures; observed root/ancestor/sentinel reparse rejected, targets не записаны. [CLI acceptance](../../apps/player/tests/owner_cli.rs): Unicode/spaces/unrelated CWD, corrupt PNG без decode, неизменные source/script bytes, только sentinel creation, stale content сохранён, Busy-before-load/sanitized failures/closed arguments.

- Read-only review нашёл неточную lifetime label и unbounded Command::output в CLI tests: исправлены `ownership=momentary-check` и общий [bounded runner](../../apps/player/tests/common/mod.rs) для всех3 player integration tests (10s deadline, stdout300KiB/stderr16KiB, concurrent drain, owned-child kill+wait на unwind). Повторный review конкретных faults не нашёл, не security proof.

- Полный `./tools/build.ps1 -Action verify` **PASS**: fmt/check workspace all-targets/Clippy-Dwarnings, **27 unit +6 integration tests**, headless11 ticks. Ignored2: реальный GPU pixel test **не запускался**, ignored helper отдельно реально запускался самими parent tests. Dev player build PASS. Финальный fmt check + docs **13 Markdown/143 local links/4 JSON blocks PASS** (без проверки anchors/remote URLs). Target **1 943 445 747 bytes (~1.810GiB)** после build, без очистки. Среда process/junction tests: Windows, локальные Fixed NTFS C: TEMP; checkout D: Fixed NTFS. Linux/remote CI/GPU не запускались.

- Scope: caller выбирает tested local Windows FS; UNC rejected, но **mapped network drive не обнаруживается**. Другие OS Unsupported (runtime не проверялся). Owner reads теперь идут через один retained root capability (component nofollow + reparse attributes по open handle), но нет verified volume/file IDs, hardlink/ancestor-race/multi-file consistency защиты, hostile concurrent sandbox или MCP host acceptance. Постоянный sentinel не мешает следующему acquire; не удалять его ради «разблокировки».



## M2-05 shared authoring semantics — 2026-11-16



- [Document validation](../../crates/luxury-scene/src/document/mod.rs) публикует маленькие `validate_name` и `Transform::validate`; Scene делегирует тот же числовой алгоритм. Документ/локальный CLI format1 не изменены, без новых dependencies/crates/wire DTO. Name: 1..128 UTF-8 bytes/nonblank/no controls; без trim/normalization. Scale включает positive f32 subnormal, quaternion tolerance1e-3 над f64 norm stored f32; no clamp.

- Три новых CPU tests: 128/129 ASCII bytes, 64/65 Cyrillic, 32/33 emoji, Unicode whitespace/control/сохранение пробелов; все оси translation/scale и representable neighbours, NaN/Inf/MAX, zero/negative/min-positive scale; обе стороны quaternion tolerance и accepted1.0005. Document round-trip сохраняет sprite/name/subnormal; зафиксирован direct-f32 decode (tiny translation→zero,1000000.01→1e6). Первый targeted test неверно ожидал decode failure только1e999: реальный serde_json также отклоняет1e39. Исправлено ожидание теста, production range rules не менялись; повторный полный verify PASS.

- [Будущий MCP contract0](../mcp/SPEC.md) согласован со stored authoring semantics, не реализован: explicit UTF-8 byte Name, distinct Translation3/Scale3, quat norm только послеf32 conversion, decoded-f64-before-f32 input bounds (не exact decimal arithmetic), required nullable parent и явный rotation→rotation_xyzw mapper. Local EntityView/offset/cursor/envelope не выдаются за wire. `assets.list` ждёт catalog kind/name/status; не фабриковать их из id/path. Wire adapter/schema fixtures отложены до реального transport consumer.

- [Capability read boundary](../../crates/luxury-scene/src/capability.rs) реализован 2026-11-21: `cap-std`/`cap-fs-ext 4.0.3` (exact pins) добавлены в scene crate, Cargo.lock получил 12 packages (267 external total), всё fetched/compiled Rust1.99.0. Один retained root `Dir`; sentinel открывается через него, manifest/scene/asset metadata читаются компонент за компонентом: `open_dir_nofollow` + reparse-attribute проверка **открытого handle**, final read-only open с `follow(No)` и той же проверкой. Junction закрывается атрибутом `0x400`, потому что cap-primitives `is_symlink` его не считает symlink; traversal/absolute components отвергаются до открытия. Тесты: happy path через ambient fixture, traversal/absolute/missing, Windows junction как промежуточный и final без записи в target; существующие owner process/junction-sentinel тесты проходят. Это не security PASS и не MCP: verified volume/file identity, hardlinks, изменяемые bytes открытого файла, multi-document consistency и mapped-network-FS classification не решены. Fetch шёл с `CARGO_HTTP_CHECK_REVOKE=false` из-за schannel `CRYPT_E_REVOCATION_OFFLINE`; это не записано в repo config, checksums lockfile сохранены, но supply-chain риск отозванного TLS-сертификата не устранён. [ADR](../architecture/ADR.md), [deps](../architecture/DEPENDENCIES.md).

- Восстановление fixture 2026-11-21: `samples/sprite-project/` обнаружен пустым после 4-дневного перерыва (внешнее удаление, не нашими командами; git отсутствует). Документы восстановлены из `include_bytes!`-фрагментов ранее собранного тестового binary — authoritative IDs/project/scene/entity/asset и значения; `checker.png` заново создан детерминированным [generate-checker.py](../../tools/generate-checker.py), 91 bytes как записано в STATUS. Targeted scene tests после восстановления PASS; docs links 150 PASS. Это не доказывает причину удаления и не гарантирует от повторения: fixture нужно считать обычными отслеживаемыми файлами, не regenerable-only.

- `./tools/build.ps1 -Action verify`: **PASS** fmt/check all-targets/Clippy-Dwarnings, **33 unit +6 integration tests**, headless11ticks; ignored GPU test не запускался, ignored helper вызывается parent process tests. Target **2 101 690 929 bytes (~1.957GiB)**, очистки нет. Docs13Markdown/157local links/4JSON PASS. Read-only review запрашивался, но оба teammate закончились fail без отчёта; независимый review не получен и не заявляется. Windows CPU only; Linux/GPU/clean-machine по-прежнему не проверены.



## M2-06 read-only MCP stdio host — 2026-11-21



- [luxury-mcp](../../crates/luxury-mcp/src/lib.rs) 0.1: MCP 2025-11-25 stdio host. Exact dependency `rmcp =3.11.0` (`default-features=false`, `server`+`transport-io`; Apache-2.0, declared MSRV1.88) + existing serde/serde_json/uuid и `tokio =1.54.1` (`rt-multi-thread`; MIT). `Cargo.lock` 307 entries = 6 local + **301 external**, +34 external к предыдущему срезу; manifests/API проверены в cached source. `supported_protocol_versions` сужен до `V_2025_11_25`: `initialize` с иной версией получает fallback **2025-11-25**, а не согласие на неизвестную версию; client, который её не поддерживает, обязан отключиться. Capabilities только `tools.listChanged=true`.

- [host.rs](../../crates/luxury-mcp/src/host/mod.rs): `ReadOnlyHost::new` берёт `ProjectOwner` до load и держит весь lifetime; второй процесс получает `PROJECT_BUSY`, другие OS — `PROJECT_OWNER_UNSUPPORTED`. Snapshot immutable. Ровно три tools: `host.info` (IDs, owner= headless/world=authoring, revision `"0"`, grants `["project.read"]`, features scene/entity read, limits), `scene.list` (All/absent, Roots=null, direct Children=UUID; UUID order; page1..200 default50; opaque one-shot UUID cursor, registry256 eviction), `entity.get` (unknown/foreign → `NOT_FOUND`, wrong session → `WRONG_SESSION`). Wire entity allowlist: `entity_id,parent_id,name,local_transform{translation,rotation_xyzw,scale}`; document `rotation` переименован, asset paths/bytes не публикуются.

- [wire.rs](../../crates/luxury-mcp/src/wire.rs): closed envelope `{contract_version:"0",session_id,ok,data,error}`, canonical lowercase non-nil UUID parser, ≤512-char sanitized errors, response budget по **фактически сериализованному `CallToolResult`** с 4096-byte запасом под JSON-RPC wrapper; oversized data → bounded `RESOURCE_LIMIT`, не усечение. [tools.rs](../../crates/luxury-mcp/src/tools/mod.rs): JSON Schema 2020-12, closed inputs/output schemas, read-only annotations; скрытые имена tools не объявлены.

- [Player entry](../../apps/player/src/main.rs): `--mcp-stdio --project ROOT` валидируется до GPU/окна и исключает `--smoke/--backend/--validate-project/--query-project/--check-owner`; на этом path GPU/window не инициализируются. stdout только MCP frames; startup/stop events (`mcp_host_ready`/`mcp_host_stop`) — stderr без root path. EOF stdin завершает runtime и освобождает owner; tokio runtime 2 workers.

- Unit tests `luxury-mcp`: **9 PASS** — closed schemas/catalog exactly3, UUID lexical/nil, envelope success/failure, oversized result budget, host scope/unknown entity, cursor paging/expiry, eviction oldest, nullable `parent_id` presence. [Process tests](../../apps/player/tests/mcp_stdio.rs): **3 PASS** — real child process initialize/initialized/tools-list/3 reads/wrong session/limit201/unknown tool, `content` text mirrors `structuredContent`, output schema/annotations, shutdown exit0, ready+stop stderr, root path не leaked; initialize с неподдерживаемой версией получает baseline 2025-11-25; invalid flag combinations rejected с пустым stdout.

- Полный `./tools/build.ps1 -Action verify`: **PASS** fmt/check all-targets/Clippy-Dwarnings, **51 passed + 2 ignored**, 0 failed, headless11 ticks. Ignored: GPU pixel test и helper — не GPU PASS. `cargo fmt --all -- --check` PASS. Docs checker **13 Markdown / 182 local links / 4 JSON blocks PASS** (anchors/remote URLs не проверяются). Target **3 034 880 370 bytes (~2.826 GiB)**, ниже 8 GiB; очистки нет. Windows CPU only; GPU/Linux/clean-machine не запускались, computer use не использовался.

- Не реализовано и не заявляется: `assets.list`/`diagnostics.start`/`jobs.*` (нет backing), любые mutations/grants/save/undo, editor MCP host, request-bytes/json-depth enforcement поверх SDK, duplicate-key политика, cancellation, revision-based cursor invalidation. Snapshot immutable, поэтому expiry возможен только по registry/page mismatch, а не по изменению scene. [MCP §4](../mcp/SECURITY.md) gate и M2 exit gate остаются открытыми; read-only успех не является security certification.



## M2-07 measured ECS choice — 2026-11-21



- ADR-005 требовал до добавления ECS сравнить compile size/простоту `bevy_ecs` с альтернативой. Временный spike (`crates/luxury-scene/tests/ecs_spike.rs`, затем удалён) собрал одинаковую нагрузку на `hecs 0.11.2` и `bevy_ecs 0.20.1`: 10 000 entities, `Position`/`Velocity`, 60 тиков, query mutation; обе суммы совпали, test PASS.

- Exact facts из cached registry: hecs — MIT OR Apache-2.0, MSRV 1.81, normal closure **4 packages** (`hecs`, `foldhash 0.2.0`, `hashbrown 0.17.1`, `spin 0.12.3`), rlib **4 139 426 B**, rmeta **1 986 352 B**. bevy_ecs (default features off, `std`) — MIT OR Apache-2.0, MSRV 1.95, normal closure **60 packages**, rlib **37 775 902 B**, rmeta **18 403 776 B**. Test profile: compile **29.86 s**, весь `cargo test` **31.1 s**, target delta **+233 432 502 B**; оба кандидата собирались вместе, отдельные cold/warm timings не заявляются.

- [ADR-017](../architecture/ADR.md#adr-017--cpu-ecs-hecs-instead-of-bevy_ecs-accepted-2026-11-21) фиксирует выбор **hecs 0.11.2** (`default-features=false`, `std`) для будущего `luxury-runtime`; bevy_ecs отклонён по dependency namespace/MSRV/rlib footprint. На момент M2-07 production dependency ещё не была добавлена: spike dev-deps и test удалены, `Cargo.lock` вернулся к **307 entries = 301 external + 6 local**; M3-01 ниже добавил runtime и hecs. Риски: hecs не даёт schedule/change detection/параллельного executor/иерархии; transient `hecs::Entity` не persistent ID; query order не render order.

- Build artifacts spike остались в общем `target/` без очистки: target **3 268 312 870 bytes (~3.044 GiB)**, ниже 8 GiB. Это не новый dependency и не runtime; [DEPENDENCIES](../architecture/DEPENDENCIES.md) и [ARCHITECTURE](../architecture/ARCHITECTURE.md) обновлены. Linux/GPU/release/parallel/performance не проверялись.

- Финальный `./tools/build.ps1 -Action verify`: **PASS** fmt/check all-targets/Clippy-Dwarnings, **51 passed + 2 ignored**, 0 failed, headless11 ticks; `Cargo.lock` 307, docs checker **13 Markdown/189 local links/4 JSON PASS** (anchors/remote URLs не проверяются). Windows CPU only; GPU/Linux/clean-machine не запускались.

- Не реализовано на момент M2-07: `luxury-runtime`, ECS world, fixed tick, gameplay, asset catalog и `assets.list`. Следующим CPU-only срезом был M3-01 runtime foundation на hecs; он выполнен ниже.



## M3-01 CPU runtime foundation + sprite extraction — 2026-11-21



- [luxury-runtime](../../crates/luxury-runtime/src/lib.rs) 0.1 добавлен в workspace (теперь **7 members**). Exact deps: `hecs =0.11.2` (`default-features=false`, `features=["std"]`; MIT OR Apache-2.0, declared MSRV 1.81) и существующий `glam =0.30.10`; `luxury-scene` даёт authoring DTO и validation. `unsafe` в коде проекта отсутствует.

- `RuntimeWorld::from_project`/`from_documents` повторно валидирует scene, создаёт приватный `hecs::World` и `BTreeMap<Uuid, hecs::Entity>`; transient ECS handles наружу не отдаются. Public API: project/scene IDs, deterministic UUID `ids()`, sorted `root_ids()`, borrowed `EntityView`, copies local/world matrix, `set_local_transform`, `sprite_instances`.

- Parent hierarchy берётся из authoring graph; world matrices считаются итеративным parent-before-child обходом, поэтому глубокая цепочка не может переполнить stack. Порядок обхода и `ids()` не зависят от archetype/query order. `set_local_transform` сначала валидирует scale/rotation/finite, затем вычисляет все prospective matrices и только после успеха коммитит local+world state; частичной мутации при ошибке нет, включая `WorldOutOfBounds`. `sprite_instances()` сохраняет document paint order, отдаёт texture asset UUID + world corners и отклоняет corners вне finite +/-1e9.

- Static `--project` presentation использует runtime как единственный источник world quads: `luxury-scene` декодирует bounded PNG textures в `TextureCatalog`, player резолвит asset UUID → texture index и передаёт painter-order quads в renderer. Второй реализации transform propagation больше нет; `--runtime-smoke` проверяет projection + extraction без GPU/окна.

- Tests: **7 unit PASS** — sample projection/extraction, stable UUID/root ordering, hierarchy matrices, mutation propagation, transactional bounds rejection, document paint order, iterative 4096-deep chain. [Process test](../../apps/player/tests/runtime_cli.rs): **1 PASS** — реальный `--runtime-smoke --project samples/sprite-project`, stdout `event=runtime_ready ... entities=1 roots=1 finite_world_transforms=1 sprites=1`, пустой stderr, GPU/window строк нет. `--project` presentation path сохранён в [project process tests](../../apps/player/tests/project_cli.rs) без GPU.

- Полный `./tools/build.ps1 -Action verify`: **PASS** fmt/check all-targets/Clippy-Dwarnings, **58 passed + 2 ignored**, 0 failed, 19 result blocks, headless11 ticks. Docs checker **13 Markdown / 199 local links / 4 JSON PASS**. `Cargo.lock` **310 entries = 303 external + 7 local**. Target **3 575 693 228 bytes (~3.330 GiB)**, ниже 8 GiB; очистки нет.

- Не реализовано и не заявляется: gameplay компоненты и системы, input actions, camera components/layers/batching/culling, reparenting, runtime asset handles/catalog, lighting/render loop, editor/MCP world, multi-world edit/play. `hecs` не даёт schedule/change detection/hierarchy; query order не render order. Windows CPU only; GPU/Linux/clean-machine не проверялись.



## M3-02 CPU fixed-step tick + velocity — 2026-11-21



- `RuntimeWorld::step(Duration)` реализует явный порядок: integrate local velocity в prospective translation → validate transforms и все world matrices → commit local+world state → increment tick. Интеграция транзакционна для всего world: `InvalidTransform`/`WorldOutOfBounds` не меняют ни transforms, ни tick. `tick()` увеличивается только успешным step; direct authoring mutations его не меняют.

- Velocity component задаётся `set_velocity(id, [f32;3])` (local-space m/s, finite ±1e6), `velocity(id)` читает, zero vector удаляет component; unknown UUID → `UnknownEntity`, invalid → `InvalidVelocity`. Velocity пока **не** authoring-поле и не сериализуется; camera/input/collision отсутствуют.

- `RuntimeRunner` владеет `luxury_core::FixedClock`; `new(world, step, max_frame, max_steps)` отклоняет invalid config (`InvalidClock`), `advance(elapsed)` выполняет bounded целые ticks и возвращает `StepPlan` со steps/alpha/dropped, `reset_clock()` отбрасывает pause debt. Wall clock внутри runtime world не читается. На момент M3-02 native player runner не использовал; M3-05 подключил его к `--project` loop.

- Tests: **11 unit PASS** в `luxury-runtime` (7 прежних + 4 новых: fixed-runner steps/remainder/alpha, velocity validation/zero-removal, transactional invalid step/no-velocity tick, invalid clock config). [Process test](../../apps/player/tests/runtime_cli.rs) по-прежнему проверяет только projection/extraction (`sprites=1`), не tick.

- Полный `./tools/build.ps1 -Action verify`: **PASS** fmt/check all-targets/Clippy-Dwarnings, **62 passed + 2 ignored**, 0 failed, 19 result blocks, headless11 ticks. Docs checker **13 Markdown / 201 local links / 4 JSON PASS**. `Cargo.lock` **310 entries = 303 external + 7 local** не изменился (path-зависимость `luxury-core` не добавила package). Target **3 625 744 520 bytes (~3.377 GiB)**, ниже 8 GiB; очистки нет.

- Не реализовано и не заявляется: input snapshot/action mappings, camera follow, collision/animation/gameplay systems, player tick/render loop, playback determinism across platforms, physics. Windows CPU only.



## M3-03 CPU input/controller + 2D camera foundation — 2026-11-21



- `MoveInput { axis:[f32;2] }` — host-sampled movement snapshot: finite, length ≤1 (epsilon 1e-6); `MoveInput::from_digital(left,right,up,down)` нормализует диагональ для равномерной скорости. `RuntimeWorld::set_move_input` хранит snapshot, который потребляют fixed ticks; live device polling в runtime отсутствует.

- `Controller { speed }` (local XY m/s, finite `(0,1e6]`) превращает input в velocity **внутри того же tick** и перекрывает manual `Velocity`; zero input останавливает. `set_controller`/`controller` валидируют unknown UUID и диапазон. `RuntimeWorld::step` порядок обновлён: controller input → integrate → validate → commit → tick; overflow остаётся транзакционным.

- `Camera2D { vertical_span }` (0.1..=1000 m) + явный `set_active_camera(Option<Uuid>)`; `camera_view()` отдаёт `CameraView2D { entity_id, center:[f32;2], vertical_span }` из world matrix, `None` без активной камеры; unknown/missing component/invalid span отклоняются. Camera follow/layers/culling отсутствуют.

- `luxury-render` получил `SpriteCamera { center, vertical_span }` и `Renderer::set_sprite_camera`; camera uniform теперь `[scale.x, scale.y, center.x, center.y]`, WGSL вычитает center до projection. Unit/naga проверяют bytes/validation/shader; **GPU path не запускался**. Player при создании presentation передаёт runtime `camera_view()` (сейчас default), но authored camera нет и tick loop отсутствует.

- Tests: **16 unit PASS** в `luxury-runtime` (11 прежних + 5 новых: input validation/digital normalization, controller same-tick movement/zero-stop/manual-velocity precedence, runner consuming one input snapshot, camera view/validation, controller overflow transaction). `luxury-render`: **4 PASS + 1 ignored GPU test** (camera bytes/validation добавлены в существующий CPU test). Player tests без изменений; `--runtime-smoke` по-прежнему проверяет только projection/extraction (`sprites=1`), не tick/input/camera.

- Полный `./tools/build.ps1 -Action verify`: **PASS** fmt/check all-targets/Clippy-Dwarnings, **67 passed + 2 ignored**, 0 failed, 19 result blocks, headless11 ticks. Docs checker **13 Markdown / 201 local links / 4 JSON PASS**. `Cargo.lock` **310 entries = 303 external + 7 local** не изменился. Target **3 670 746 738 bytes (~3.419 GiB)**, ниже 8 GiB; очистки нет.

- Не реализовано и не заявляется: key/button→action mapping, gamepad, camera follow/smoothing, collision, animation, authored gameplay, player tick/render loop, GPU-проверка camera shader. Windows CPU only.



## M3-04 Authored gameplay schema + CPU simulation harness — 2026-11-21



- Scene format поднят до **schema 2**: optional `gameplay { player: UUID, move_speed: f32, camera { entity: UUID, vertical_span: f32 } }`; `Gameplay`/`GameplayCamera` закрыты `deny_unknown_fields`. Schema 1 по-прежнему читается без gameplay; gameplay при schema 1, schema 3+ и неизвестные поля отвергаются с явной ошибкой. Manifest остаётся schema 1.

- Validation: ссылки player/camera обязаны указывать на существующие entity, camera entity может совпадать с player; `move_speed` finite `(0,1e6]` m/s, `vertical_span` finite `[0.1,1000]` m. Значения не clamp/normalize; authored JSON не переписывается. Sample `samples/sprite-project/main.scene.json` переведён на schema 2 (player=camera root, speed 3.0, span 6.0); query/MCP test fixtures очищают gameplay перед подменой entity IDs.

- `RuntimeWorld::from_project`/`from_documents` после validation прикрепляет `Controller` к player и `Camera2D` к authored camera, затем делает её активной. Прямой runtime API сохранён; тест `authored_gameplay_installs_controller_and_active_camera` проверяет controller, active camera, центр из world matrix, движение за 1 s и отказ v1+gameplay (`InvalidProject`).

- Player получил `--simulate-project` (требует `--project`, несовместим с presentation/GPU/runtime-smoke/validate/MCP/query/owner): читает authored gameplay, создаёт `RuntimeRunner` (10 ms, max 8 steps/100 ms), подаёт digital right input на 120 тиков и проверяет tick count, displacement `move_speed*1.2 s` (tolerance 1e-3) и camera follow. Вывод `event=simulation_complete schema=2 ... ticks=120 move_speed=3.000000 player_x=3.599997 expected_dx=3.600000 camera_span=6.000000 camera_x=3.599997`; окно/GPU/PNG/запись не запускаются.

- Player `--validate-project`/`--runtime-smoke` теперь печатают фактический `schema_version` проекта вместо hardcoded 1; schema 2 sample проходит оба read-only режима. Process test `simulation_runs_authored_gameplay_without_gpu` проверяет exit 0, событие/числа/schema, пустой stderr и отсутствие GPU/window маркеров.

- Tests: **17 PASS** в `luxury-runtime` (16 прежних + authored gameplay test), **17 PASS** в `luxury-scene`, **9 PASS** в `luxury-mcp` (fixtures обновлены), **2 PASS** в `runtime_cli` (runtime-smoke + simulation). Остальные срезы без регрессий.

- Полный `./tools/build.ps1 -Action verify`: **PASS** fmt/check all-targets/Clippy-Dwarnings, **69 passed + 2 ignored**, 0 failed, 19 result blocks, headless11 ticks. Ignored: renderer GPU pixel test и owner helper — не GPU PASS. Docs checker **13 Markdown / 203 local link / 5 JSON PASS** (anchors/remote URLs не проверяются). `Cargo.lock` **310 entries = 303 external + 7 local** не изменился. Target **3 672 971 614 bytes (~3.421 GiB)**, ниже 8 GiB; очистки нет.

- Не реализовано на момент M3-04 (закрыто в M3-05): window tick/render loop, реальный keyboard sampling и action mapping; collision, camera follow-offset/smoothing, несколько игроков, runtime UI, полноценная игра; GPU path, Linux и clean-machine не запускались. Windows CPU only.



## M3-05 Native fixed-step loop + keyboard sampling + dynamic sprite quads — 2026-11-21



- [movement.rs](../../apps/player/src/movement.rs): `MovementKeys` snapshot снимает физические WASD/Arrow keys, с logical fallback для synthetic events; `set` возвращает изменение, diagonal нормализуется через `MoveInput::from_digital`. Focus loss очищает snapshot, поэтому зажатая клавиша не продолжает движение после переключения окна.

- [play.rs](../../apps/player/src/play.rs): `PlaySession` владеет `RuntimeRunner` (10 ms step, max 8 steps/100 ms frame) и mapping texture UUID→renderer slot. `advance(elapsed)` исполняет bounded fixed ticks, затем отдаёт `PlayFrame { camera, quads }`; отсутствие texture slot в runtime extraction — ошибка, а не пустой кадр.

- Renderer: sprite vertex buffer заранее ограничен 4096 quads × 6 vertices × 32 bytes и создаётся с `VERTEX|COPY_DST`; `Renderer::set_sprite_quads` валидирует texture index/corners/tint и переписывает только vertex stream, сохраняя texture bind groups. Unit test покрывает validation/overflow без GPU.

- Player `--project` loop: elapsed ограничен `MAX_FRAME`, `draw` обновляет camera uniform и quads из runtime, затем present; occlusion/resize/suspend не накапливают неограниченный долг. `StepPlan.steps/dropped` аккумулируются в `event=playback_metrics` при выходе. `--simulate-project`, `--runtime-smoke`, MCP/query/owner режимы не изменены.

- Tests: **8 unit PASS** в player binary (2 movement + 1 `PlaySession` sample session + 5 существующих), включая проверку sprite dx и authored camera ≈3 m за 1 s на sample. `luxury-render`: **4 PASS + 1 ignored GPU test**; `luxury-player` integration: 3 MCP + 1 owner + 1 project + 1 query + 2 runtime = **8 PASS**. Реальный window/GPU path не исполнялся, pixel verification не заявляется.

- Полный `./tools/build.ps1 -Action verify`: **PASS** fmt/check all-targets/Clippy-Dwarnings, **72 passed + 2 ignored**, 0 failed, headless11 ticks. Ignored: renderer GPU pixel test и owner helper — не GPU PASS. `cargo fmt --all -- --check` PASS. Docs checker **13 Markdown / 205 local links / 5 JSON PASS** (anchors/remote URLs не проверяются). `Cargo.lock` **310 entries = 303 external + 7 local** не изменился. Target **3 678 825 296 bytes (~3.426 GiB)**, ниже 8 GiB; очистки нет. Windows CPU only; GPU window path, Linux и clean-machine не запускались.

- Не реализовано и не заявляется: camera follow-offset/smoothing, цели/win/lose/restart, gamepad, animation, runtime UI, полноценная 2D-игра; GPU window path, Linux и clean-machine не запускались. Windows CPU only.



## M3-06 AABB collision foundation — 2026-11-21



- [document.rs](../../crates/luxury-scene/src/document/mod.rs): `SCENE_SCHEMA_VERSION = 3`, optional `Entity.collider: Option<Collider>` с local `half_extents: [f32;2]`. Validation требует schema 3 для collider, finite значения в `[1e-3,1e6]`; scene versions 1–3 читаются, schema 4+ и collider под версией <3 отвергаются. Добавлен migration note и unit test на version gate/bounds; round-trip/closed-schema tests не ослаблены.

- [runtime](../../crates/luxury-runtime/src/lib.rs): `ColliderComponent(Collider2D)` прикрепляется при projection; `collider(id)`, `collider_bounds(id)` и `colliding_pairs()` дают conservative world AABB из transformed local corners (hierarchy/scale учитываются), unknown UUID — `UnknownEntity`, entity без collider — `None`; touching edges не считаются overlap. `step()` разрешает authored root player против остальных collider entities axis-separated sweep: сначала X, затем Y по сдвинутому X. Стена останавливает движение, вдоль неё можно скользить, большая delta не туннелирует, уже перекрытый старт не выталкивается; non-root player collider отвергается при projection.

- [sample](../../samples/sprite-project/main.scene.json): обновлён на scene schema 3 с player collider `[0.5,0.5]` при sprite 2×2. Прямой путь свободен, поэтому `--simulate-project` сохраняет `expected_dx=3.600000`/`player_x=3.599997`; process assertion обновлён на `schema=3`.

- Tests: `luxury-runtime` **21 PASS** (17 прежних + 4: hierarchy/scale bounds, overlap/touching query, wall stop/slide/no-tunnel, non-root rejection); `luxury-scene` **18 PASS** (+1 schema/collider validation). Player unit **8 PASS**, integrations 3 MCP + 1 owner + 1 project + 1 query + 2 runtime = **8 PASS**; render **4 PASS + 1 ignored GPU**, runtime 21, scene 18, mcp 9, owner integration 2 + 1 ignored, metadata integration 1. `cargo fmt --all -- --check`, workspace check и Clippy `-D warnings` PASS.

- Полный `./tools/build.ps1 -Action verify`: **PASS**, **77 passed + 2 ignored**, 0 failed, headless 11 ticks; `cargo fmt --all -- --check`, workspace check и Clippy `-D warnings` PASS. Final target **3 681 172 381 bytes (~3.428 GiB)**, ниже 8 GiB; очистки нет. Docs checker **13 Markdown / 208 local links / 6 JSON PASS** (anchors/remote URLs не проверяются). `Cargo.lock` не менялся. Ignored — renderer GPU pixel test и owner helper, не GPU PASS. Реальный window/GPU path, Linux и clean-machine не запускались; Windows CPU only.



## M3-07 Goal/hazard rules + restart — 2026-11-21



- [document.rs](../../crates/luxury-scene/src/document/mod.rs): `SCENE_SCHEMA_VERSION = 4`; optional `Entity.trigger: Option<Trigger>` с `kind: goal|hazard` и local `half_extents: [f32;2]`. Validation требует schema 4 для trigger, finite `[1e-3,1e6]`, authored gameplay и collider у player; player сам не может нести trigger. Scene versions 1–4 читаются; trigger под версией <4, неизвестные поля и невалидные комбинации отвергаются. Schema-3 collider остаётся доступен, sample `sprite-project` не менялся; round-trip/closed-schema tests не ослаблены.

- [runtime](../../crates/luxury-runtime/src/lib.rs): `TriggerComponent { trigger, active }`, `GameStatus { Playing, Won, Lost }`, `trigger`/`trigger_active`, `game_status`, `goals_total/collected/remaining`, `restart_game`; `RuntimeRunner::restart_game` также сбрасывает clock remainder. `step()` после collision sweep и prospective matrices проверяет player AABB против active trigger AABB: touching не срабатывает, hazard приоритетнее goal, collected goal деактивируется, победа только при всех authored goals; после win/loss tick/transforms/счётчики заморожены. Restart восстанавливает authored transforms/triggers, обнуляет velocity/input/goals/tick и сохраняет controller/camera, не перечитывая документы.

- [sample](../../samples/collect-project/main.scene.json): новый schema 4 CPU sample: player collider `[0.5,0.5]`, две goal-зоны на прямой, hazard вне прямой; [manifest](../../samples/collect-project/luxury.project.json) и [checker](../../samples/collect-project/checker.png) скопирован из sprite sample. `--simulate-project` на sprite sample по-прежнему schema 3/3.6 m; `--simulate-game` на collect sample двигает player вправо до `status=won`, проверяет все goals, заморозку и restart (`playing`, `0/2`, tick 0, authored position, zero input).

- Tests: `luxury-runtime` **23 PASS** (21 + goal-collect/win/freeze/restart, hazard precedence/terminal freeze); `luxury-scene` **19 PASS** (+schema 4 trigger gate/gameplay/player-collider/bounds). Player unit **8 PASS**; process integrations **3 MCP + 1 owner + 1 project + 1 query + 3 runtime = 9 PASS**. `--validate-project samples/collect-project` PASS (`schema=4`, 4 entities, 1 asset); `--simulate-game` PASS (`status=won`, `ticks=101`, `goals=2/2`, `restart_*` checks). `cargo fmt`, targeted check и Clippy `-D warnings` PASS.

- Полный `./tools/build.ps1 -Action verify`: **PASS**, **81 passed + 2 ignored**, 0 failed, headless 11 ticks; fmt/check all-targets/Clippy-Dwarnings PASS. Ignored — renderer GPU pixel test и owner helper, не GPU PASS. Docs checker **13 Markdown / 214 local links / 7 JSON PASS** (anchors/remote URLs не проверяются). `Cargo.lock` не менялся (310 entries = 303 external + 7 local). Target **3 685 896 422 bytes (~3.432 GiB)**, ниже 8 GiB; очистки нет. Windows CPU only; реальный window/GPU path, Linux и clean-machine не запускались.



## M3-08 HUD data model + pause/restart — 2026-11-21



- [runtime](../../crates/luxury-runtime/src/lib.rs): public `GameHud { status, goals_total, goals_collected, goals_remaining, tick }` и `RuntimeWorld::hud()` — immutable snapshot для будущего HUD/diagnostics; рендеринга, layout, текста и accessibility нет.

- [play session](../../apps/player/src/play.rs): `PlayHud { game, elapsed, paused }` в каждом `PlayFrame`; `elapsed` выводится из `tick × 10 ms` и замирает вместе с run. `set_paused`/`toggle_pause` очищают input и сбрасывают clock; paused или terminal run исполняет zero ticks и `reset_clock()`, поэтому unpause не догоняет накопленное время. `restart()` снимает pause, вызывает `RuntimeRunner::restart_game()` и возвращает исходный HUD.

- [controls](../../apps/player/src/movement.rs): физические `P` (pause toggle) и `R` (restart) как one-shot `ControlAction`; synthetic logical fallback. `PlaySession` pause/restart очищают `MovementKeys` и runtime input; Escape по-прежнему закрывает окно. Native loop печатает переходы `event=game_status|game_pause|game_restart`; видимого HUD/overlay нет.

- Tests: player unit **10 PASS** (8 + controls + pause/freeze/restart session test); `luxury-runtime` **23 PASS** (+ `GameHud` assertions в win/lose tests). Process integrations **9 PASS** не изменились. `cargo fmt`, targeted Clippy `-D warnings` и workspace check PASS.

- Полный `./tools/build.ps1 -Action verify`: **PASS**, **83 passed + 2 ignored**, 0 failed, headless 11 ticks; fmt/check all-targets/Clippy-Dwarnings PASS. Ignored — renderer GPU pixel test и owner helper, не GPU PASS. Docs checker **13 Markdown / 217 local links / 7 JSON PASS** (anchors/remote URLs не проверяются). `Cargo.lock` не менялся (310 entries = 303 external + 7 local). Target **3 686 240 175 bytes (~3.433 GiB)**, ниже 8 GiB; очистки нет. Windows CPU only; реальный window/GPU path, Linux и clean-machine не запускались.



## M3-09 optional Kira generated audio cues — 2026-11-21



- [player audio](../../apps/player/src/audio.rs): `AudioEngine<B>` (`Audio = AudioEngine<CpalBackend>`) на `kira =0.12.6` (`default-features=false`, `features=["cpal"]`; [ADR-018](../architecture/ADR.md)) генерирует короткие 48 kHz mono `StaticSoundData` тоны для `Cue::{Goal, Won, Lost}` (880 Hz / 90 ms, 660 Hz / 220 ms, 220 Hz / 300 ms). `Audio::new()` при ошибке аудиоустройства не прерывает запуск (`event=audio_unavailable`).

- [controls](../../apps/player/src/movement.rs) и [native loop](../../apps/player/src/main.rs): physical `M` (с logical fallback) через `ControlAction::Mute` переключает mute (`event=audio_mute`); в muted состоянии `play()` возвращает `Ok(false)` без постановки звука в mixer. В `draw()` переходы в `Won`/`Lost` проигрывают `Cue::Won`/`Cue::Lost`, рост `goals_collected` играет `Cue::Goal`; `Restart` сбрасывает `last_game_status` и `last_goals`.

- Tests: `luxury-player` unit **12 PASS** (10 + `generated_cues_are_short_finite_and_non_empty` + `mock_backend_plays_and_mute_skips_mixer_output` на `kira::backend::mock::MockBackend`); `luxury-runtime` **23 PASS**, `luxury-scene` **19 PASS**, process integrations **9 PASS**.

- Полный `./tools/build.ps1 -Action verify`: **PASS**, **85 passed + 2 ignored**, 0 failed, headless 11 ticks; fmt/check all-targets/Clippy-Dwarnings PASS. Ignored — renderer GPU pixel test и owner helper, не GPU PASS. `Cargo.lock` **329 entries = 322 external + 7 local** (+19 audio/cpal packages). Target **4 110 263 546 bytes (~3.828 GiB)**, ниже 8 GiB; очистки нет. Windows CPU only; реальный audio device output, GPU window path, Linux и clean-machine не запускались. Audio asset loading и музыкальный трек не реализованы.



## M3-10 screen-space bitmap HUD & status overlay — 2026-11-21



- [luxury-render](../../crates/luxury-render/src/sprite.rs): добавлены `OverlayQuad`, `OverlayScene` (до 2048 quads, 1..256 textures, общий 64 MiB texture budget) и `Renderer::set_overlay`/`set_overlay_quads` в [lib.rs](../../crates/luxury-render/src/lib.rs) поверх общего `QuadBatch`, объединяющего последовательные quads одной текстуры в один draw call; экранный проход рисуется поверх world `SpriteBatch` в том же render pass с physical-pixel orthographic projection `(0, 0)..(width, height)` и per-quad UV `[u0, v0, u1, v1]`.

- [player HUD](../../apps/player/src/hud.rs) и [native loop](../../apps/player/src/main.rs): встроенный 5×7 bitmap atlas (без font-зависимостей) и `1x1` solid tint текстура отображают панель `GOALS X/Y  TIME MM:SS.T` + `P PAUSE  R RESTART  M MUTE/MUTED`, а при `Paused` / `Won` / `Lost` выводят центральный баннер (`PAUSED`, `YOU WIN`, `GAME OVER`). При `suspended()` флаги `sprites_uploaded`/`overlay_uploaded` сбрасываются для корректного пересоздания при resume.

- Tests: `luxury-render` **5 PASS + 1 ignored** (+ `validates_overlay_projection_and_bounds`); `luxury-player` unit **13 PASS** (+ `atlas_and_hud_quads_validate_and_reflect_status`); `luxury-runtime` **23 PASS**, `luxury-scene` **19 PASS**, process integrations **9 PASS**.

- Полный `./tools/build.ps1 -Action verify`: **PASS**, **87 passed + 2 ignored** (19 result blocks), 0 failed, headless 11 ticks; fmt/check all-targets/Clippy-Dwarnings PASS. Docs checker **PASS: 13 Markdown files, 226 local file links, 7 JSON examples**. `Cargo.lock` без изменений (**329 entries = 322 external + 7 local**). Target **4 111 496 877 bytes (~3.829 GiB)**, ниже 8 GiB; очистки нет. Windows CPU only; GPU pixel presentation overlay, реальный audio device output, Linux и clean-machine не запускались.



## M4-01 command gateway (authoring backend) — 2026-11-24



- [gateway](../../crates/luxury-scene/src/gateway/mod.rs): engine-owned single writer for the authoring world. `Operation = create | rename | set_transform | delete | reparent`; a batch of 1..128 operations is validated in full on a proposed `Scene` before commit, so an invalid tail leaves bytes, revision and undo stack untouched. Optimistic `revision: u64` (`REVISION_CONFLICT`, `REVISION_EXHAUSTED`), `NO_CHANGE`, `PLAY_ACTIVE`, leaf-only delete, session tombstones for deleted IDs, bounded undo/redo (100 entries / 16 MiB, oldest expiry) and `UNDO_NOT_ALLOWED`/`UNDO_EXPIRED`. MCP actor is grant-checked (`scene.write`/`scene.delete`/`project.save`); GUI is the trusted human path. Undo IDs and receipts are session-local deterministic UUIDs; no RNG dependency was added.

- [idempotency](../../crates/luxury-scene/src/gateway/mod.rs): up to 1024 `request_key` receipts with a canonical fingerprint of scope/revision/operations/actor; replay returns the stored receipt, changed payload gives `IDEMPOTENCY_CONFLICT`, capacity gives `IDEMPOTENCY_CAPACITY`, an interrupted in-flight key gives `REQUEST_INPROGRESS`. Failed requests release their key before commit.

- Первый [protected save](../../crates/luxury-scene/src/capability.rs) реализовал staged replace одного startup-документа с отказом для hardlinks и внешних изменений digest. В следующем срезе устранена отдельная загрузка digest и раздельное владение gateway/lock; см. ниже. Save не повышает ревизию и не является multi-file transaction.

- Tests: `luxury-scene` **25 unit PASS** (7 gateway cases: batch atomicity, undo/redo and ID restore, stale/exhausted revision, idempotency replay/conflict, undo ownership rules, grants/play/tombstones, leaf delete) and **2 gateway save integration PASS** (persist→reload with content hash, receipt replay, external-edit conflict twice, hardlink rejection, no leftover staging). Windows-only tests are marked `cfg(windows)`; Linux save is not claimed.

- Полный `./tools/build.ps1 -Action verify`: **PASS**, **95 passed + 2 ignored**, 0 failed, headless 11 ticks; fmt/check all-targets/Clippy `-D warnings` PASS. Ignored — renderer GPU pixel test и owner helper, не GPU PASS. `Cargo.lock`: **329 package entries** (пакетный набор не изменился; у `luxury-scene` добавлена зависимость `sha2 0.11.1` из локального кэша, offline/`--locked` прошли). Target **4 263 274 184 bytes (~3.970 GiB)**, ниже порога 8 GiB; очистки не выполнялись. Windows CPU only; GPU, audio device, Linux и clean-machine не запускались.

- Граница: MCP write tools, editor shell, hierarchy/inspector/viewport и GUI undo ещё не подключены к gateway. Контракт и модель угроз остаются требованиями; security acceptance gate [SPEC §9](../mcp/SPEC.md#9-этапы-и-критерии-допуска) / [SECURITY §8](../mcp/SECURITY.md#8-security-acceptance-gate-ещё-не-выполнен) **не пройден**.



## M4-02: границы gateway и MCP-адаптера — 2026-11-24



- [Адаптер](../../crates/luxury-mcp/src/host/mod.rs): ошибки apply/undo/save получают ревизию под уже взятым gateway lock, без повторного захвата; страница и cursor строятся по той же ревизии под одним guard. Create требует явный nullable `parent_id`; wire transform проверяет границы decoded f64 до перевода в f32, затем использует общий document validator.

- [Владение](../../crates/luxury-scene/src/owner.rs): `into_gateway(self, session_id)` заменяет `open_gateway(&self, …)`. Persistent gateway удерживает OS-lock до собственного drop. [Saver](../../crates/luxury-scene/src/capability.rs) привязан к проверенному parent и basename; исходные identity/digest связаны с bytes, которые действительно загрузились. Ошибки после создания staging проходят один путь cleanup; это best effort, не crash recovery. Save закрыт во время play.

- Публичный процесс не принимает `--mcp-grants` и не объявляет `scene.apply`, `scene.undo`, `scene.save`. Write budget в `host.info` равен нулю. Разрешённые и отклонённые мутации проверяются внутри адаптера, не через публичный stdio.

- Windows CPU `./tools/build.ps1 -Action verify`: PASS (fmt, check всех targets, Clippy `-D warnings`, 103 passed, 2 ignored, 0 failed; headless 11 ticks). В том числе 14 тестов адаптера, 3 stdio process tests и 5 интеграционных тестов сохранения. Target: **4 274 565 918 bytes (~3.981 GiB)**; очистки не было. GPU, реальные audio devices и Linux не запускались.

- Перед включением записи: обеспечить admission сырых JSON-кадров (byte/depth/duplicates), ограничение работы и pre-commit cancellation. Для сохранения остаются проверка типа/локальности тома, backup/recovery и квалификация replace на заявленной FS. Не считать M4/security gate закрытым.



## M4-03: инварианты истории, replay и dirty — 2026-11-24



- [Gateway](../../crates/luxury-scene/src/gateway/mod.rs): batch применяется к предложенной сцене с собственной копией tombstones, поэтому create+delete одного ID внутри batch не освобождает его повторно; лимит живых ID и tombstones — 65 536. Undo хранит только затронутые entities с исходными индексами и восстанавливает painter order (порядок массива читает runtime). Redo переносит запись без дублирования payload.

- Receipt ключ — `(actor, tool, request_key)`, fingerprint — SHA-256 нормализованных аргументов, а не сырой JSON строкой. Повтор apply/undo требует действующих `scene.write`/`scene.delete`, даже если команда уже зафиксирована; повтор save — действующего `project.save`. Новые команды в play отклоняются `PLAY_ACTIVE`, но утерянный ответ уже завершённой команды возвращается без второго commit. `dirty` — сравнение canonical DTO с последним успешным save, а не «всегда true после undo».

- Undo budget учитывает payload обоих направлений и owned names, а не только inverse. Форматирование pretty JSON и его файловый лимит 1 MiB отделены от сравнения истории: загруженная компактная сцена, чьё pretty-представление больше лимита, всё равно редактируется и откатывается.

- Проверка (Windows CPU, `./tools/build.ps1 -Action verify`): PASS, **107 passed + 2 ignored, 0 failed**, headless 11 ticks; fmt/check/Clippy `-D warnings` PASS. Новые регрессии: смешанный batch с transient create/delete и восстановлением порядка, scoped receipt keys и replay после отзыва `scene.delete`, replay в play, save→undo→redo с `dirty` по содержимому. Target: **4 275 336 584 bytes (~3.982 GiB)**. GPU/audio/Linux не запускались.

- Остались известные ограничения: GUI `reparent` игрока с collider проходит document validation, но отклоняется runtime (существовавший до M4-03 разрыв, отдельная задача). Публичный stdio по-прежнему read-only.



## M4-04: raw-frame admission перед SDK — 2026-11-24



- [admission.rs](../../crates/luxury-mcp/src/admission.rs): `AdmittedReader` оборачивает stdin до `AsyncRwTransport`. Каждый newline-кадр проверяется до появления JSON-значения: ≤256 KiB, глубина ≤32, запрет повторного ключа объекта (raw-байтовое сравнение имён). Нарушение закрывает поток — SDK штатно завершает сессию, owner lease освобождается, в stderr пишется `event=mcp_admission_refused reason=request_bytes|json_depth|duplicate_key`, exit 0. Отказ до `initialize` трактуется как чистое завершение, а не `Runtime`-сбой.

- Найденный и исправленный баг: когда во входном чанке лежало несколько кадров, байты после первого `\n` терялись. Теперь непотреблённый хвост чанка сохраняется; юнит- и процессный тесты доставляют три кадра из одной записи. Ответы SDK приходят конкурентно и не в порядке запросов — тест собирает их по `id`.

- Проверка (Windows CPU, `./tools/build.ps1 -Action verify`): PASS, **113 passed + 2 ignored, 0 failed**, headless 11 ticks; fmt/check/Clippy `-D warnings` PASS. Новые тесты: 3 unit admission, 2 process (три отказа с проверкой освобождения owner lock; multi-frame delivery). Target: **4 296 612 646 bytes (~4.002 GiB)**. GPU/audio/Linux не запускались.

- Ограничения: duplicate-key не canonical (`"a"` и `"\u0061"` считаются разными) — консервативно, не расширяет права. `host.info.limits` публикует `request_bytes:262144` и `json_depth:32` как реально действующие. In-flight replay и pre-commit cancellation на transport-уровне не проверены. Публичная запись в MCP остаётся закрытой.



## M4-05: отмена до commit через SDK cancellation — 2026-11-24



- [Gateway](../../crates/luxury-scene/src/gateway/mod.rs): `CommandScope { actor, session_id, scene_id, expected_revision, request_key }` и методы `apply_cancellable`/`undo_cancellable`/`save_cancellable`. Исходные сигнатуры сохранены как обёртки (`&|| false`), поэтому 56 существующих GUI/тестовых вызовов не менялись; `CommandScope` убрал 8-аргументные сигнатуры, на которые справедливо указал Clippy `too_many_arguments`. Токен наблюдается после `begin()` (grants, replay, in-flight) и строго до commit: отмена возвращает `CANCELLED` + `current_revision`, не меняет state/history и не расходует ключ.

- Обнаружено по ходу и исправлено: первая версия проверяла отмену **до** gateway, из-за чего отменённый повтор уже committed команды возвращал `CANCELLED` вместо receipt — нарушение собственного контракта. Тест поймал это; проверка перенесена внутрь gateway после admission.

- Транспортные тесты по реальному SDK-циклу на in-memory duplex (без rmcp client feature и новых зависимостей): (1) `notifications/cancelled` в той же записи, что и мутация, — 8/8 прогонов commit не происходит, `scene.list` подтверждает revision `0`; (2) отмена после ответа на commit не откатывает (revision остаётся `1`). Хелпер останавливает сервис явно через `cancellation_token` — 0,13 с вместо 120 с ожидания SDK drain.

- Важное наблюдение про SDK: rmcp **не отправляет ответ** на запрос, который сам отменил. Клиент не получает ни `ok`, ни `CANCELLED`; исход нужно узнавать последующим чтением. Зафиксировано в SPEC §6 — это влияет на клиентский UI до включения записи.

- Проверка (Windows CPU, `./tools/build.ps1 -Action verify`): PASS, **115 passed + 2 ignored, 0 failed** (116 tests), headless 11 ticks; fmt/check/Clippy `-D warnings` PASS. Lockfile без изменений. Target: **4 325 506 504 bytes (~4.028 GiB)**. (Число исправлено 2026-11-24: ранее было записано 117 по ошибке ручного подсчёта; проверено программно по `test result`-блокам.) GPU/audio/Linux не запускались.

- Не проверено: отмена длинных операций (все текущие команды синхронны и короткие), in-flight replay на transport-уровне. Публичная запись в MCP остаётся закрытой.



## M4-06: owner lease при disconnect — 2026-11-24



- Транспортный тест `owner_lease_is_released_only_after_the_service_shuts_down` на реальном SDK-цикле: `scene.apply` **отвечен** (handler заведомо завершил commit), после чего `ProjectOwner::try_acquire` даёт `PROJECT_BUSY`, пока сервис жив; после EOF и завершения shutdown lease освобождается. Это закрывает SPEC §6 «shutdown ждёт worker до освобождения project lock» как **последовательность**, а не как тайминг. Мутационная проверка: с обратным утверждением (ожидание раннего освобождения) тест падает.

- **Закрыто в раунде 36** (`eof_during_an_in_flight_request_still_answers_it_and_releases_the_owner_after`, [mcp_stdio.rs](../../apps/player/tests/mcp_stdio.rs)): два запроса back-to-back (`scene.list`, `entity.get`) → **немедленный EOF** (drop stdin) → оба ответа приходят после закрытия stdin (`ok:true`, порядок не фиксирован — rmcp обслуживает конкурентно), процесс выходит 0, lease освобождается только после shutdown (`ProjectOwner::try_acquire` успешен лишь тогда; до EOF — `is_err`). Сценарий доказан как **наблюдаемый результат**, не как тайминг-гадание. Историческая формулировка границы: отдельный сценарий «EOF приходит, пока handler ещё выполняется» считался не доказанным как тайминг-тест. Первая версия такого теста проходила и при нагрузке в 2 сущности, то есть ловила не активный handler, а сам факт живого сервиса; переформулирована, чтобы утверждать только то, что действительно наблюдается. Lease всё равно не может освободиться раньше handler, потому что gateway принадлежит сервису (`Arc`) и дропается только с ним — но это следует из владения, а не из отдельного измерения.

- Попутно найдено несоответствие лимитов: pretty-JSON тратит ~459 байт на «голую» сущность (350 в изоляции + отступы вложенности), поэтому **файловый лимит 1 МиБ ограничивает сцену ≈2280 сущностей, хотя схема допускает 4096**. Для прототипа не критично, но это реальный потолок для редактора; записан в known issues.

- Проверка (Windows CPU, `./tools/build.ps1 -Action verify`): PASS, **116 passed + 2 ignored, 0 failed** (117 tests), headless 11 ticks; fmt/check/Clippy `-D warnings` PASS. Lockfile без изменений. Target: **4 326 365 285 bytes (~4.029 GiB)**. (Число исправлено 2026-11-24: ранее было записано 118 по ошибке ручного подсчёта.)

- Не проверено: разрыв во время активного handler как отдельный тайминг-сценарий.



## M4-07: in-flight replay на transport-уровне — 2026-11-24



- Транспортный тест `identical_requests_in_one_flight_commit_once_and_share_the_receipt` на реальном SDK-цикле: четыре `scene.apply` с одинаковыми аргументами и `request_key` (разные JSON-RPC ids) уходят **одной записью**, затем `scene.list`. Все четыре отвечены с `ok:true` и **байт-в-байт одинаковым** `data` (receipt), `revision_after = "1"`, сущность существует ровно один раз. Инвариант: host держит один gateway lock на всё время `begin`→commit→`finish` без `await`, поэтому дубликат блокируется на mutex, затем находит `Done` и получает replay — `REQUEST_INPROGRESS` через SDK недостижим, и второй commit невозможен.

- SDK отвечает конкурентные запросы в произвольном порядке: первый вариант теста останавливался на первом ответе `scene.list` и видел лишь 3 из 4 ответов. Это артефакт теста, не потеря ответа — исправлено сбором до EOF после закрытия writer.

- Мутационная проверка: с **разными** `request_key` на каждый id тест падает (`ok == false`) — gateway корректно отвечает `REVISION_CONFLICT` на `expected_revision: 0` после уже выполненного первого запроса. Это показывает, что тест различает replay и независимые команды, а не проходит случайно.

- Это последний из transport-гейтов M4, заявленных в STATUS. Публичная запись в MCP по-прежнему закрыта: все write-тесты идут через in-process адаптер с grants, публичный stdio остаётся read-only.

- Проверка (Windows CPU, `./tools/build.ps1 -Action verify`): PASS, **114 passed + 2 ignored, 0 failed** (116 tests по `--list`, 20 `test result`-блоков), headless 11 ticks; fmt/check/Clippy `-D warnings` PASS. Lockfile без изменений. Target: **4 327 087 685 bytes (~4.030 GiB)**. Числа прошлых срезов M4-05/M4-06 исправлены (раньше завышены ручным подсчётом).



## M4-08: backup при save и явное recovery — 2026-11-24



- [SceneSaver::save](../../crates/luxury-scene/src/capability.rs) теперь перед заменой переименовывает исходный документ в `<name>.bak` (same-directory rename, без копирования), затем staging занимает живое имя. Оба rename не атомарны вместе, но **любое прерывание оставляет на диске хотя бы одну полную версию**: до первого rename ничего не изменилось; между ними старая версия лежит в `.bak`, новые байты — под staging-именем; после обоих жива новая. Устаревший `.bak` от ранее прерванного save заменяется: он уже не является последней хорошей копией. При ошибке после первого rename документ возвращается из `.bak` под живое имя.

- `ProjectOwner::recover_backup(self)` — **явная** операция восстановления после ошибки загрузки: manifest должен читаться, `.bak` обязан парситься как полная сцена для этого manifest, иначе ничего не устанавливается. Живой документ на месте → recovery отклоняется; повреждённый/чужой `.bak` → отклоняется и остаётся нетронутым для осмотра пользователем. Recovery никогда не автоматическое и не молчаливое (QUALITY §61, правило «не подменять ошибку успехом»).

- Тесты ([gateway_save.rs](../../crates/luxury-scene/tests/gateway_save.rs)): (1) реальный save кладёт в `.bak` ровно заменённую версию; смоделированное прерывание (живой файл удалён, `.bak` на месте) → проект не грузится → `recover_backup().into_gateway()` загружает **предыдущую** версию (новой сущности нет), `.bak` поглощается, остаётся один источник истины; (2) recovery отклоняется при живом документе и при повреждённом `.bak`, ничего не перезаписывая.

- Границы: `.bak` — одна предыдущая версия, не история; durability (fsync каталога после rename) не заявляется; crash между двумя rename на реальном сбое питания не моделировался — проверен порядок операций и путь восстановления, а не отказ диска. Mapped network drive по-прежнему не классифицируется.

- Проверка (Windows CPU, `./tools/build.ps1 -Action verify`): PASS, **116 passed + 2 ignored, 0 failed** (118 tests), headless 11 ticks; fmt/check/Clippy `-D warnings` PASS, без предупреждений. Lockfile без изменений. Target: **4 327 586 551 bytes (~4.030 GiB)**.



## M4-09: durability replace — flush каталога на NTFS — 2026-11-24



- Вопрос «fsync каталога» проверен эмпирически на заявленной ФС (локальный Fixed NTFS), а не по памяти: `FlushFileBuffers` на каталоге, открытом **только на чтение**, даёт `ERROR_ACCESS_DENIED` (5); на каталоге с `GENERIC_WRITE|GENERIC_READ` + `FILE_FLAG_BACKUP_SEMANTICS` — успешно. Capability-`Dir` в cap-primitives открывается read-only, поэтому существующий handle для flush не годится.

- [flush_directory](../../crates/luxury-scene/src/capability.rs): после двух rename открывает каталог **относительно capability** (`open_with(".")`, write+read, `BACKUP_SEMANTICS`, share all — handle только сбрасывает, никому не мешает), проверяет `is_dir()`, вызывает `sync_all()`. Ошибка flush = ошибка save: caller обещан durable replace, а не cached. Без новых зависимостей (`custom_flags` уже использовался в этом файле). Non-Windows — no-op с явным комментарием, ничего не заявляется.

- Мутационная проверка: без `.write(true)` save **падает** на `sync_all` (access denied) — доказано, что flush реально выполняется и не является no-op; «тест прошёл» само по себе этого не доказывало.

- Границы: flush сбрасывает метаданные rename на диск, но реальный сбой питания не моделировался; NTFS журналирует метаданные, поэтому гарантия относится к состоянию «после успешного save + crash», а не к произвольному отказу диска. ReFS/exFAT/FAT и mapped network drive не проверялись; `.bak` остаётся одной предыдущей версией.

- Проверка (Windows CPU, `./tools/build.ps1 -Action verify`): PASS, **116 passed + 2 ignored, 0 failed** (118 tests), headless 11 ticks; fmt/check/Clippy `-D warnings` PASS, без предупреждений. Lockfile без изменений. Target: **4 327 609 731 bytes (~4.030 GiB)**.



## M4-10: edit/play separation на границе gateway — 2026-11-24



- Внешний блокер подтверждён повторной проверкой кэша: `egui`/`eframe`/`iced`/`slint` отсутствуют в локальном registry (есть только `winit 0.30.13` и `accesskit` как зависимости wgpu-стека). ROADMAP M4 п.1 требует bounded UI spike (egui vs GPUI-CE) до оболочки — offline он невозможен. Поэтому срез взят в **логике редактора**, которую UI потом обернёт тонким слоем.

- Пробел: `set_play_active(bool)` был свободным переключателем без привязки к snapshot — редактор мог включить play, забыв взять документы, или выключить, пока play-мир жив. Заменено типизированным API: [`begin_play() -> PlaySession`](../../crates/luxury-scene/src/gateway/mod.rs) возвращает **владеющую копию** документов (`LoadedProject`) для `RuntimeWorld::from_project`; `end_play(session)` обязателен и снимает блокировку; `PlaySession` — `#[must_use]`, drop сам по себе play не завершает. Существующий `set_play_active` сохранён для тестов/внутренних нужд.

- Инвариант, доказанный тестом `play_session_isolates_authoring_state_from_runtime_mutations` (luxury-runtime): gateway → `begin_play` → реальный `RuntimeWorld` → контроллер двигает игрока 10 тиков (позиция реально меняется) → authoring-сцена, revision и dirty **не изменились**; `apply` во время play → `PLAY_ACTIVE`; `end_play` возвращает документы, равные авторским; следующая команда проходит с `revision_before == revision` (той же, что до play). Обратного пути из play в authoring нет.

- Мутационная проверка: без установки `play_active` в `begin_play` тест падает (`Ok` вместо `PlayActive`) — запрет команд действительно проверяется.

- Проверка (Windows CPU, `./tools/build.ps1 -Action verify`): PASS, **117 passed + 2 ignored, 0 failed** (119 tests), headless 11 ticks; fmt/check/Clippy `-D warnings` PASS, без предупреждений. Lockfile без изменений. Target: **4 337 626 826 bytes (~4.040 GiB)**.

- Не проверено: UI-оболочка (заблокирована offline), одновременный editor+MCP+play, «apply from play» opt-in (не входит в v0). Публичная запись в MCP по-прежнему закрыта.



## M6: решение по scripting — ADR-019, Lua отложен — 2026-11-24



- Прямой spike Lua **невозможен offline**: `mlua`/`rhai`/`piccolo` отсутствуют в локальном registry (перепроверено), MSVC `cl.exe` не в PATH. Это зафиксировано в ADR-019 как ограничение, а не замаскировано: сравнение — измеренный Rust-only против известных свойств Lua, **не** измерение обеих сторон.

- Измерение Rust-only на **реальной новой механике** (спринт: `Gameplay.sprint_multiplier` additive с `serde(default=1.0)`, валидация `[1,10]`, `MoveInput.sprint`, умножение в `step`, `set_sprint_multiplier`): компилятор заставил явно посетить **7** constructors `Gameplay` (в Lua — 7 молчальных `nil` → ошибка в игре); типовая опечатка → **1,23 с**, 15 строк / 634 Б с hint «similar name exists»; полная итерация правило → зелёный тест **3,89 с** warm (25 тестов за 0,06 с; baseline 4,65 с/24); footprint player 19 МБ debug без VM; ~70 строк + 2 теста.

- **Решение: отложить Lua.** Gameplay остаётся на Rust; Lua/`mlua` в 1.0 не включается до конкретной механики, где hot-reload окупает sandbox/quotas/stale-handle/state-migration стоимости (ни одна не измерена). Триггеры пересмотра записаны в ADR. Это осознанное решение по ROADMAP M6, а не «потом сделаем».

- Тесты: `sprint_scales_controller_speed_only_while_held` (1,5 м ходьба / 3,0 м спринт / возврат / default 1 / невалидные отклонены), `sprint_multiplier_is_additive_and_validated` (старый JSON → 1.0, round trip, диагностика называет поле). Migration note — в PROJECT_FORMAT.

- Проверка (Windows CPU, `./tools/build.ps1 -Action verify`): PASS, **119 passed + 2 ignored, 0 failed** (121 tests), headless 11 ticks; fmt/check/Clippy `-D warnings` PASS. Lockfile без изменений. Target: **4 338 542 374 bytes (~4.040 GiB)**.

- Не проверено: Lua runtime/footprint/sandbox (offline), hot-reload в любом виде, release-профиль, Linux. ADR-018 (`kira`) занят — scripting получил номер ADR-019.



## M5-01: player settings и release-held-actions — 2026-11-24



- **Settings как данные** ([settings.rs](../../apps/player/src/settings.rs)): `PlayerSettings { muted, volume 0..=1, text_scale 0.75..=2.0, reduced_motion }` — закрытый JSON (`deny_unknown_fields`), bounded 64 KiB, валидация называет поле. Хранится **вне проекта** (`%APPDATA%/LuxuryEngine/player.settings.json`, XDG `~/.config/luxury-player/settings.json`, override `LUXURY_PLAYER_SETTINGS`): настройки игрока — не данные сцены. Отсутствующий файл = первый запуск (defaults, файл **не** создаётся при загрузке); повреждённый/чужой/вне диапазона — **ошибка, файл не переписывается** (правило «не подменлять ошибку успехом»); save — staging + fsync + rename, как в движке.

- **Wiring в player**: загрузка при старте, `muted` применяется к `Audio` до первого звука, `M` toggle сохраняет настройки (`event=settings_saved`); ошибки сохранения сообщаются и не прерывают игру. Clippy `-D warnings` поймал первую версию модуля как dead code — модель без интеграции не считалась готовой, wiring обязателен.

- **Sprint input** (M6-механика была недоступна в player): `MovementAction::Sprint` на обоих физических Shift и логическом Shift, через единый `action_for_key → keys.set → keys.input()`.

- **M5 п.2 «потеря фокуса не оставляет зажатые действия»** — тест `sprint_is_bound_and_focus_loss_releases_all_held_actions`: Right+Sprint зажаты → `clear()` (вызывается на `Focused(false)`) → input полностью `ZERO` **включая sprint**; повторное нажатие после возврата фокуса снова регистрируется. До этого сброс при потере фокуса существовал, но не был покрыт тестом.

- Тесты settings: round trip + отсутствие staging-остатков; 5 видов повреждённых файлов → `Corrupt`/`Invalid`, файл побайтово нетронут; oversized → `Corrupt`; диагностика называет поле, save невалидного отклонён.

- Проверка (Windows CPU, `./tools/build.ps1 -Action verify`): PASS, **124 passed + 2 ignored, 0 failed** (126 tests), headless 11 ticks; fmt/check/Clippy `-D warnings` PASS. Lockfile без изменений. Target: **4 339 130 274 bytes (~4.041 GiB)**.

- Границы M5 (не закрыто): UI меню как такового нет (заблокировано offline вместе с editor UI); `text_scale`/`reduced_motion`/`volume` **сохраняются, но ещё не применяются** к HUD/аудио — применение требует UI и будет следующим срезом; gamepad не подключён (gilrs отсутствует в кэше); accessibility backend (accesskit есть в кэше, интеграция не делалась); screen reader для viewport не проверялся. Матрица accessibility не публикуется — рано.



## M5-02: text_scale и volume применяются — 2026-11-24



- **`text_scale` → HUD** ([hud.rs](../../apps/player/src/hud.rs)): `build_quads` получает пятый аргумент, множитель применяется к DPI-масштабу `((h/270)*text_scale).clamp(2,5).round()`. Потолок `5.0` сохранён, поэтому большое значение на маленьком окне не выталкивает текст за экран; layout по-прежнему подгоняет панель под контент. Невалидное (NaN/∞/≤0) трактуется как `1.0` — NaN-прямоугольников не бывает. Тест `text_scale_enlarges_hud_but_never_leaves_the_window`: панель реально шире при `2.0`; при `0.75`/`2.0`, win-баннере и окне 320×180 все rect конечны и неотрицательны; garbage → байт-в-байт как `1.0`; на высоком окне (DPI уже у потолка) `2.0` не меняет rect. Мутация: без умножения тест падает (`290 vs 290`).

- **`volume` → audio** ([audio.rs](../../apps/player/src/audio.rs)): `AudioEngine::set_volume(0..=1)` через kira `main_track().set_volume(Decibels, Tween)` — API проверен по исходникам kira 0.12.6 в кэше (`decibels.rs`, `track/main/handle.rs`), не по памяти. Линейное значение → `20·log10(v)`, `0 → SILENCE`; mute остаётся отдельным переключателем. Master track, а не отдельные звуки — баланс authored-кью сохраняется. Тест `master_volume_applies_to_the_main_track_and_refuses_invalid_values` на mock backend: 0.0/0.001/0.25/0.5/1.0 применяются, микшер работает после каждого; −0.1/1.5/NaN/∞ отклоняются, трек остаётся рабочим.

- **Wiring**: при старте `muted` и `volume` применяются к `Audio` **до первого звука**; `text_scale` уходит в `build_quads` из `self.settings`. Все 6 прежних callers `build_quads` обновлены с `1.0` — их поведение байт-в-байт прежнее (существующий тест «все quad-ы внутри окна» теперь прогоняется через новый путь).

- **`reduced_motion`**: применяется **нечему** — в player нет ни одной анимации/перехода/shake (проверено grep по `shake|flash|fade|lerp|transition|animate`). Настройка сохраняется; будет применена к первому появившемуся эффекту. Эффект ради галочки не добавлялся (YAGNI).

- Проверка (Windows CPU, `./tools/build.ps1 -Action verify`): PASS, **126 passed + 2 ignored, 0 failed** (128 tests), headless 11 ticks; fmt/check/Clippy `-D warnings` PASS. Lockfile без изменений. Target: **4 339 223 458 bytes (~4.041 GiB)**.

- Не проверено: реальное звучание на устройстве (CPU-verify, mock backend), rendered HUD на GPU/DPI, изменение `text_scale`/`volume` в runtime (клавиш/меню нет — применяется при старте), Linux.



## M7-01: 3D camera как чистая CPU-математика — 2026-11-24



- **Карта блокеров M7 (проверена листингом кэша 2026-11-24):** `gltf` crate **отсутствует** → п.2 (glTF static mesh) и п.5 (skin/clip) — внешний блокер offline; `rapier3d`/`parry3d` отсутствуют → п.7 (Rapier 3D) — внешний блокер. `glam =0.30.10` уже прямая зависимость `luxury-runtime` (ADR-017), второй `glam 0.34.3` в lockfile — транзитивный от wgpu, не мой. Поэтому первый срез M7 взят из п.1: **3D camera и transform-проверки без GPU/glTF**.

- [camera3d.rs](../../crates/luxury-runtime/src/camera3d.rs): `Camera3D { fov_y, near, far }` с валидацией (fov — **открытый** диапазон `(0, 179)`, near/far — конечные bounded, `far > near` — пустой frustum не камера); `CameraPose3D { eye, forward, up }` ортонормализует up относительно forward и отклоняет вырожденные (нулевой forward/up, forward ∥ up — нет однозначного roll, NaN); `CameraView3D::view_projection(aspect)` → `[[f32;4];4]` в **column-layout glam, идентичном 2D `world_matrix`** — рендерер загружает обе матрицы одинаково; `project_point` → NDC `[-1,1]²` + depth `[0,1]`, `None` для точек сзади/за far/сбоку. Правая система, +Y вверх, взгляд −Z, depth `[0,1]` под wgpu.

- **API проверен по исходникам glam 0.30.10 в кэше**, не по памяти: `perspective_rh` (`w = h/aspect`), `look_to_rh`, `mul_vec4`, `to_cols_array_2d`/`from_cols_array_2d`. Выдуманный `transform_point4` пойман компилятором и заменён на `mul_vec4`.

- **Найден по ходу и закрыт баг валидации:** диапазон `0.0..179.0` в Rust **включает** `0.0` — fov `0°` (пустой frustum) проходил бы проверку. Тест `validation_rejects_empty_frustum_and_garbage` поймал это; валидация стала строгой (`<= 0`, `>= 179`). Моя ожидание `col(0)[0]=2.0` при aspect 2 тоже было неверно — по формуле glam это `0.5`; исправлен тест, не код.

- Тесты (4): projection конечна и совпадает с формулой fov; валидация отклоняет пустой frustum и garbage (fov 0/180/NaN, near 0, far≤near, far ∞, aspect 0/−1/NaN); pose ортонормализует и отклоняет вырождения; **end-to-end**: точка прямо по курсу → центр NDC, +x → положительный NDC x, +y вверх, depth растёт с расстоянием, точка сзади/за far/далеко сбоку отсекается.

- Проверка (Windows CPU, `./tools/build.ps1 -Action verify`): PASS, **130 passed + 2 ignored, 0 failed** (132 tests), headless 11 ticks; fmt/check/Clippy `-D warnings` PASS. Lockfile без изменений (0 новых зависимостей). Target: **4 340 189 493 bytes (~4.042 GiB)**. 2D-регрессия: все прежние тесты зелёные, поведение 2D не менялось.

- Не проверено: GPU-upload матрицы и rendered 3D (нет GPU-пути для 3D), интеграция camera в authoring scene/формат, look-at/кватернионный ввод pose, 3D-коллизии, glTF, skinning, PBR, shadow — все ждут либо glTF/Rapier offline-блокеров, либо следующих срезов. 3D-пример не является playable.



## M7-02: 3D-коллизии на authored AABB без Rapier — 2026-11-24



- [world3d.rs](../../crates/luxury-runtime/src/world3d/mod.rs): чистый CPU-модуль **без ECS и без Rapier** (`rapier3d`/`parry3d` отсутствуют в кэше — блокер). `Aabb3` (строгое пересечение, касание граней = нет коллизии — как 2D `Aabb2`), `Body3D { half_extents, dynamic, aabb }`, `World3D` с persistent UUID. **Семантика 2D `sweep_axis` обобщена на 3 оси** (`sweep_axis3`): perpendicular-перекрытие проверяется на обеих остальных осях; оси разрешаются в порядке **Y → X → Z**, чтобы персонаж сначала «встал» на пол (grounded), потом скользил горизонтально. Touching не считается коллизией, поэтому покоящееся тело стабильно.

- **Контроллер**: горизонтальный input нормализуется по диагонали (как `MoveInput` 2D), скорость × dt; вертикаль — гравитация + jump-импульс `JUMP_SPEED=5` только с земли, `MAX_FALL_SPEED=50`; приземление (падение остановлено полом, не потолком) обнуляет `vertical_velocity`. Порядок и инварианты зафиксированы доком модуля.

- **Валидация**: extents конечные >0 и центр в пределах мира; **начальное пересечение тел отвергается** (`InitialOverlap`) — мир не стартует в проникающем состоянии; дубликат UUID; скорость/гравитация/delta (0..1 с); статическое тело не может быть персонажем; step без персонажа — no-op.

- Тесты (4): покой на полу без дрейфа за 100 тиков **и `vertical_velocity == 0` после приземления**; остановка у стены по x с точностью до грани и скольжение вдоль неё по z при зажатой стене; jump с земли видимой высоты, приземление, **траектория с зажатым jump в воздухе совпадает с чистым баллистическим падением байт-в-байт 40 тиков** (jump в воздухе не перезапускается) и оба приземляются на один тик/точку; полный набор отказов валидации.

- **Мутационная проверка нашла слабое место тестов**: без сброса `vertical_velocity` при приземлении позиционные тесты оставались зелёными (sweep всё равно ставил тело на пол) — скорость копилась скрытно (`-0.098` после 100 тиков). Добавлен аксессор `vertical_velocity()` и явный assert `== 0.0`; теперь мутация ловится (`left: -0.0981, right: 0.0`). Тест нагружен.

- По ходу компилятор поймал мой индекс `horizontal[2]` у массива длины 2 (`unconditional_panic`) — исправлено на `[1]` до запуска.

- Проверка (Windows CPU, `./tools/build.ps1 -Action verify`): PASS, **134 passed + 2 ignored, 0 failed** (136 tests), headless 11 ticks; fmt/check/Clippy `-D warnings` PASS (`needless_range_loop` исправлены на итераторы). Lockfile без изменений (0 новых зависимостей). Target: **4 341 445 835 bytes (~4.043 GiB)**. 2D-регрессия зелёная.

- Не проверено: интеграция в authoring scene/формат (тела задаются API), иерархия transforms для 3D-тел, повёрнутые/non-AABB коллайдеры, несколько динамических тел/толкание, Rapier как замена (блокер), GPU/rendered 3D, 3D-пример playable (нет цели/завершения/restart в 3D).



## M7-03: 3D-игра — цели, hazard, победа, заморозка, restart — 2026-11-24



- Игровые правила перенесены в `World3D` **по семантике 2D** (прочитано `evaluate_game_rules`/`restart_game`): `TriggerKind3D { Goal, Hazard }`, `Trigger3D` — **не тела**, не блокируют движение (отдельная карта); `GameHud3D` (status, goals_total/collected, tick); `GameStatus` переиспользован из 2D, не дублирован. Hazard имеет **приоритет** над одновременной целью (тот же тик → `Lost`, цель не засчитывается); все цели → `Won`; после terminal **run заморожен** (нет движения, нет тиков, `Won` не может «переключиться»). `restart_game` восстанавливает **authored-позиции** (`Body3D.authored` хранится при создании), реактивирует триггеры, обнуляет tick/скорость/grounded; персонаж, гравитация и триггеры остаются установленными. Конструкторы `Body3D::static_box/dynamic_box` закрывают construction sites.

- **CPU-симуляция 3D-примера** (`goals_collect_win_freeze_and_restart_in_3d`): персонаж на полу, цель на x=4; реальная ходьба (~0.75 с, `ticks > 50`) → `Won`, цель израсходована, стоит на полу; 50 тиков input+jump после победы → позиция и tick **не меняются**; restart → authored-позиция по x и высоте, триггер активен, tick 0, не grounded; **повторно играется до победы**. `hazard_loses_with_precedence_over_a_simultaneous_goal`: цель и hazard в одной точке → `Lost`, `goals_collected == 0`, цель не собрана, персонаж дошёл (триггеры не блокируют), заморозка после поражения.

- **Две мутационные проверки поймали именно те сценарии**: без приоритета hazard персонаж собирает цель и **не проигрывает за 600 тиков** (тест precedence падает); без заморозки падают оба gameplay-теста. Исходник восстановлен, 6/6 зелёные.

- По ходу: `GameStatus` живёт в `luxury-runtime`, не в `luxury_scene` — импорт исправлен; `World3D` получил явный `Default` (`status: Playing`, `gravity: 0`) вместо derive, т.к. `GameStatus` не `Default`; 3 вызова `insert` для триггеров заменены на `insert_trigger` (компилятор поймал).

- Проверка (Windows CPU, `./tools/build.ps1 -Action verify`): PASS, **136 passed + 2 ignored, 0 failed** (138 tests), headless 11 ticks; fmt/check/Clippy `-D warnings` PASS. Lockfile без изменений. Target: **4 342 397 840 bytes (~4.044 GiB)**. 2D-регрессия зелёная.

- Статус «3D playable»: **закрыт на уровне CPU-логики** (движение, столкновения, взаимодействие с целью, завершение, restart — как в exit gate), **но не standalone и не rendered**: нет authoring-формата 3D-сцены, нет 3D-рендер пути, player не запускает `World3D`, GPU/glTF/PBR/shadow/skin — блокеры/следующие срезы. Заявление «3D-пример проходится standalone» **не делается**.



## M7-04: authoring 3D-сцена в формате (schema 5) → `World3D::from_scene` — 2026-11-24



- **Архитектурное решение**: 3D — **отдельный** верхнеуровневый блок `scene3d: Option<Scene3D>`, а не 3D-поля в 2D-`entities`. Документ **либо 2D, либо 3D**: `scene3d` + `entities`/`gameplay` в одном файле отвергается (`"scene3d cannot be mixed with 2D entities or gameplay"`) — иначе в одном файле было бы два источника истины физики (инвариант ARCHITECTURE). Поле additive (`#[serde(default)]`), `SCENE_SCHEMA_VERSION` 4 → **5**, gating `scene3d requires scene schema_version 5`; старые документы 1–4 читаются без изменений.

- `Scene3D { bodies, triggers, character, speed, gravity, camera }` в [document.rs](../../crates/luxury-scene/src/document/mod.rs): тела — world-aligned boxes (`id, name, half_extents, center, dynamic`), триггеры (`kind` переиспользует 2D `TriggerKind`), `Camera3DDocument` зеркалит runtime `Camera3D`. Закрытые structs (`deny_unknown_fields`). **Валидация с теми же пределами, что runtime** (defence in depth, не вторая схема): 1..=4096 тел, уникальные non-nil ID **между телами и триггерами**, character существует и dynamic, extents конечные >0, координаты в ±1e9, speed/gravity/fov/near/far — те же диапазоны, forward/up ненулевые. Каждая ошибка называет поле.

- **`World3D::from_scene(&Scene3D)`** ([world3d.rs](../../crates/luxury-runtime/src/world3d/mod.rs)): проекция 1:1 тел/триггеров/персонажа/гравитации/camera (`camera_view()`; вырожденная камера → `WORLD3D_INVALID_CAMERA`). Сквозной тест `authored_scene3d_document_projects_into_a_playable_world`: **JSON-строка → `Scene::parse` → `from_scene` → победа за реальное время (4 м/с до x=4, 50<ticks<200) → restart восстанавливает authored-мир**; camera даёт конечную view-projection при 16:9. Документный тест `scene3d_is_versioned_exclusive_and_validated`: round trip байт-стабилен; gating; смешивание; 6 видов нарушений с именем поля; неизвестное поле внутри `scene3d` отвергается (tamper через JSON value, не через подстроку).

- Fallout от роста схемы пойман тестом: `rejects_versions…` считал `5` будущей версией — обновлён (`SCENE_SCHEMA_VERSION + 1`), добавлено явное «5 без scene3d валидна». 3 construction-site `Scene {…}` получили `scene3d: None`.

- Проверка (Windows CPU, `./tools/build.ps1 -Action verify`): PASS, **138 passed + 2 ignored, 0 failed** (140 tests), headless 11 ticks; fmt/check/Clippy `-D warnings` PASS. Lockfile без изменений. Target: **4 348 727 838 bytes (~4.048 GiB)**. 2D-регрессия зелёная.

- Границы: 3D-сцена пока **не загружается из проекта на диске** (`ProjectDirectory`/capability читает manifest+scene; нужен 3D-sample и путь `--project` в player/headless — следующий срез), нет иерархии/поворота/mesh, glTF/skin/PBR/shadow/GPU — блокеры. «Standalone 3D» по-прежнему не заявляется.



## M7-05: 3D-sample на диске + `--simulate-game3d` — путь «проект → standalone» для 3D — 2026-11-24



- [samples/cube3d-project](../../samples/cube3d-project/main.scene.json): manifest schema 1 + сцена **schema 5** с `scene3d`: Player (dynamic), Floor, Wall (static, за целью — скольжение/стоп проверяются путем), Goal на x=4, `speed 4`, `gravity 9.81`, camera. Без ассетов (3D-коробкам PNG не нужен). UUID выверлены (первая попытка имела 11-значную группу у Floor — парсер отверг, это и есть strict-проверка UUID).

- **`--simulate-game3d --project <root>`** в `luxury-player` (CPU, без окна/GPU) по образцу 2D `--simulate-game`: `load_project` → `scene3d` → `World3D::from_scene` → ходьба +x до terminal → проверка `Won`, все цели собраны, **заморозка** (20 тиков left+jump не меняют AABB и tick), `restart_game` → Playing, tick 0, goals 0, **authored-позиция**. Отказ с понятным сообщением: нет `scene3d` (`"requires scene3d; use schema_version 5"`), нет goal. Исключения опций (`--smoke`/`--backend`/`--mcp-stdio`/`--validate-project`/другие simulate) добавлены во **все** ветки, usage обновлён.

- Фактический прогон: `event=game3d_simulation_complete schema=5 … status=won ticks=76 goals=1/1 start_x=0.000000 won_x=3.039998 restart_status=playing restart_goals=0/1 restart_ticks=0 restart_x=0.000000`. `--validate-project samples/cube3d-project` → `event=project_valid schema=5 entities=0`.

- Integration-тесты (`runtime_cli.rs`, +2): `game3d_simulation_walks_collides_wins_and_restarts_without_gpu` (включая разбор `won_x` и диапазон 2.5..=4.0 — персонаж **реально** дошёл), `game3d_simulation_refuses_a_2d_project_with_a_clear_message` (collect-project → stderr с сообщением, пустой stdout). Unit-тест парсера опций расширен существующим списком отказов (`--simulate-game3d` без `--project`, с `--smoke`, с `--backend`, и т.д. — те же 8 случаев, что у 2D).

- Проверка (Windows CPU, `./tools/build.ps1 -Action verify`): PASS, **140 passed + 2 ignored, 0 failed** (142 tests), headless 11 ticks; fmt/check/Clippy `-D warnings` PASS. Lockfile без изменений. Target: **4 349 655 466 bytes (~4.047 GiB)**. 2D-регрессия зелёная (все 2D simulate/CLI-тесты без изменений).

- **Статус M7 exit gate после среза**: «3D-пример проходится standalone» — закрыто **для CPU-harness** (`luxury-player --simulate-game3d` — тот же бинарник, что и графический player, с реальным `load_project` с диска и отказами). **Не закрыто и не заявляется**: окно/рендер 3D (нет 3D-прохода в renderer), animated character/glTF skin+clip/idle-walk (gltf crate — offline-блокер), PBR/directional shadow (GPU + нет 3D-пайплайна), Rapier 3D (блокер), упаковка для Linux. Визуально 3D-пример **не отображается** — только симулируется.

## M7-06: чтение `scene3d` через read-only query CLI и MCP stdio — путь «проект → редактор/MCP» для 3D — 2026-11-24

- **Три слоя, один allowlist.** `SceneSnapshot` ([query.rs](../../crates/luxury-scene/src/query.rs)) получил `scene3d_summary()` (скаляры + counts + camera), `body3d(id)`/`trigger3d(id)` (binary search по UUID) и `scene3d_list/page_at` с теми же `MAX_PAGE_ITEMS`/`InvalidLimit`/`InvalidOffset`, UUID-отсортированными страницами и cursor-семантикой (identity + kind + limit). 2D-документ → `NotFound`, а не пустая страница, которая читалась бы как «3D-сцена без объектов». `Body3DView`/`Trigger3DView` — allowlist: документные поля, не входящие в shape, не публикуются.
- **CLI**: `luxury-player --query-project <root> --scene3d bodies|triggers|summary [--offset N --limit 1..200]` — тот же envelope `luxury-scene-query-v1`/`untrusted-project-data`, тот же `bounded_json` (256 KiB до записи в stdout), `--entity`/`--scene3d` взаимоисключающие. Фактический прогон на [samples/cube3d-project](../../samples/cube3d-project/main.scene.json): `summary` → `body_count:3, trigger_count:1, speed:4.0, camera.fov_y:60.0`; `bodies --limit 2 --offset 1` → срез с `total:3, next_offset:null`; 2D collect-project → `"This project has no scene3d; use schema_version 5"`.
- **MCP**: новый read-only tool `scene3d.list` ([tools.rs](../../crates/luxury-mcp/src/tools/mod.rs), [host.rs](../../crates/luxury-mcp/src/host/mod.rs)) — через **тот же gateway boundary и cursor registry**, что `scene.list`; отдельного пути к данным нет. `CursorEntry` теперь `filter: Option<EntityFilter>` + `scene3d: Option<Kind>`: 2D-cursor в `scene3d.list`, 3D-cursor в `scene.list`, другой `kind`/`limit`, повторное использование → `CURSOR_EXPIRED`. 2D-документ → `NOT_FOUND`. Закрытые input/output schemas (`additionalProperties:false`, `kind` enum, `limit` max 200); `host.info.features` += `scene3d.read`; каталог — **четыре** read tools, grant по-прежнему только `project.read`.
- **Тесты (+4, всего 144 passed + 2 ignored = 146)**: unit `scene3d_queries_are_sorted_paged_and_cursor_bound` (реальный sample; 2D → NotFound; UUID-порядок; границы; cursor bound to kind/limit/identity); integration `query_cli::scene3d_summary_bodies_and_triggers_are_readable_without_gpu` (envelope-ключи, allowlist-ключи body, paging, 8 отказов опций, 2D-отказ, inventory byte-identical, cwd пуст); process `mcp_stdio::scene3d_is_readable_over_stdio_with_bound_cursors` (initialize → tools/list → summary/bodies/triggers → cursor paging покрывает тот же UUID-порядок → kind-bound/single-use cursor → 2D-cursor-изоляция → таблица ошибок `VALIDATION_ERROR`/`CURSOR_EXPIRED`; stdout protocol-only enforced by `recv`); `scene3d_list_reports_not_found_on_a_2d_project_instead_of_an_empty_page`. Существующие `tools/list`-ожидания обновлены 3→4.
- По ходу: Rust-замыкание `response` в 2D-ветке не generic — 3D строит `Response` явно; `&str` в wire-типе требовал lifetime от `gateway.scene()` — заменено на owned `String`, чтобы lock не протекал через borrow в данных; тест поймал f32-раундтрип `9.81 → 9.8100004196167` (теперь с допуском) и порядок `Player < Floor` по UUID (моё ожидание было неверным — сортировка верна); PowerShell-якоря дважды не совпали после `cargo fmt` — правки через edit.
- **Migration note**: публичный MCP-каталог вырос на один read tool — additive, `contract_version` остаётся `"0"` (расширение каталога, не смена контракта); клиентов, перечисляющих tools по индексу, нет. `CursorEntry` — внутренняя структура. SPEC §5/§7/§9 и inventory-таблица обновлены.
- Проверка (Windows CPU, `./tools/build.ps1 -Action verify`): PASS, **144 passed + 2 ignored, 0 failed** (146 tests), headless 11 ticks; fmt/check/Clippy `-D warnings` PASS (поймал unused `scope` в тесте — удалён). Lockfile без изменений. Target: **4 386 403 846 bytes (~4.085 GiB)** — прирост от пересборки mcp/scene/runtime; до warning-порога 8 GiB далеко. 2D-регрессия зелёная (все прежние stdio/query тесты без изменений, кроме счётчика tools).
- Границы: чтение 3D **есть**, записи 3D через MCP **нет** (`scene.apply` оперирует 2D-entities; 3D-mutations потребуют операций `body3d.*` в gateway — отдельный срез с grants/undo/idempotency). Рендер 3D по-прежнему отсутствует: редактор/MCP видят 3D-сцену как данные, но не отображает её. Linux/GPU/CI — внешние блокеры.
- **Путь «проект → редактор/MCP» для 3D** закрыт на уровне read-only (CLI и stdio); полный путь «проект → редактор → сохранение → standalone» для 3D требует 3D-записи в gateway.

## M7-07: 3D-запись в command gateway + MCP `scene.apply` — путь «проект → редактор/MCP → сохранение → standalone» для 3D замкнут — 2026-11-24

- **Семь 3D-операций в том же `Operation` enum** ([gateway.rs](../../crates/luxury-scene/src/gateway/mod.rs)): `CreateBody3D`, `SetBody3D` (частичное обновление), `DeleteBody3D`, `CreateTrigger3D`, `SetTrigger3D`, `DeleteTrigger3D`, `SetScene3D` (`character/speed/gravity/camera`; на документе без `scene3d` — открывает блок с **явными** character/speed/gravity, без скрытых дефолтов, и поднимает `schema_version` до 5). Не отдельный tool/путь — те же atomic batch / optimistic revision / idempotency key / undo / grants: delete 3D требует `SceneDelete` (как 2D), `Mcp` без `SceneWrite` → `PermissionDenied`, replay тем же key+payload возвращает тот же receipt, иной payload → `IdempotencyConflict`. Локальная валидация полей — те же пределы, что `Scene3D::validate`; кросс-записные правила (unique ID в общем пространстве тел/триггеров, dynamic character, формат запрещает смешивание с 2D) обеспечивает whole-scene validation **до** commit — batch атомарен по построению.
- **Undo**: `UndoOp::RestoreScene3D { before }` — весь блок целиком (≤4096 записей, без painter-order — exact и проще обратных операций), включая `None` → документ возвращается к 2D; tombstones удалённых 3D ID снимаются при undo и ставятся при delete.
- **Два дефекта найдены тестами, не глазами**: (1) `apply_operations` ставил tombstone только для 2D `Delete` — удалённый 3D ID можно было переиспользовать как trigger/body в той же сессии; исправлено (+ undo снимает). (2) `SetScene3D` на schema-4 документе не повышал версию — сохранённый файл не проходил бы собственную валидацию (`scene3d requires schema_version 5`); исправлено (`max(SCENE_SCHEMA_VERSION)`). Оба регресса теперь покрыты assertions.
- **MCP wire** ([tools.rs](../../crates/luxury-mcp/src/tools/mod.rs), [host.rs](../../crates/luxury-mcp/src/host/mod.rs)): 7 новых закрытых `oneOf`-веток в `scene.apply` schema (`create_body3d … set_scene3d`), `deny_unknown_fields` DTO, `camera` absent/null/object как у `parent_id`, `map_operation` → `Operation`. In-process адаптер, grants выдаёт host. `scene3d.list` читает результат через тот же gateway.
- **Тесты (+5, всего 149 passed + 2 ignored = 151)**: gateway `scene3d_authoring_is_atomic_validated_and_undoable` (2D с контентом не открывается; открытие без speed/gravity → Validation; атомарный batch уровень+триггер+камера; atomic-отказ `wall + character→static`; delete character → Validation; ID collision body↔trigger → Validation; unknown → NotFound; no-op → NoChange; частичное обновление трёх видов + camera clear; undo → level → **2D-документ**; tombstone после delete; undo delete), `scene3d_writes_follow_mcp_grants_and_replay` (schema-4 → schema-5 на реальных sprite-project документах; PermissionDenied → grant → replay same receipt → IdempotencyConflict → delete без SceneDelete → undo). MCP `scene3d_is_authored_read_back_saved_and_undone_through_mcp`: apply → `scene3d.list` видит → atomic-отказ → **`scene.save` пишет файл** → `Scene::parse(on_disk)` == gateway scene → undo → `NOT_FOUND`. `scene3d_wire_shapes_are_closed_and_validated`: 5 отказов (неполное тело, неизвестный kind, 2-элементный вектор, лишнее поле, открытие без speed/gravity) + валидный commit. Player `a_gateway_authored_3d_project_plays_to_a_win_standalone`: документ, созданный **gateway c MCP-актором**, на диск → `--simulate-game3d` → `status=won goals=1/1`.
- По ходу: `temp_project(0)` в MCP-тестах оказался **не пустым** (sprite-project: schema 3, 1 entity) — моя неверная предпосылка; 3D-тесты используют `bare_project(0)`; undo — тоже commit (revision растёт), save — нет; `Option<Option<T>>` в `SetScene3D.camera` требует `match` по вложенному option; Rust-замыкания/`&str`-lifetime в wire — owned `String`.
- Проверка (Windows CPU, `./tools/build.ps1 -Action verify`): PASS, **149 passed + 2 ignored, 0 failed** (151 tests), headless 11 ticks; fmt/check/Clippy `-D warnings` PASS. Lockfile без изменений. Target: **4 430 484 955 bytes (~4.126 GiB)**. 2D-регрессия зелёная.
- **Статус exit gate M7 «путь проект → редактор/MCP → сохранение → standalone для 3D»**: замкнут **на уровне in-process MCP-адаптера + CPU-harness** (read `scene3d.list` → write `scene.apply` с 3D-операциями → `scene.save` → валидный schema-5 файл → `--simulate-game3d` побеждает). **Не закрыто и не заявляется**: публичный stdio write по-прежнему закрыт (grants выдаёт host, не текст запроса), GUI-редактор для 3D отсутствует, окно/рендер 3D, glTF/skin/PBR/shadow (offline/GPU блокеры), Rapier, Linux. Migration note: `Operation` enum расширен additive, `contract_version` остаётся `"0"`; существующие 2D wire-формы не изменились.

## M7-08: редактор-цикл 3D на CPU (author → play freeze → World3D → resume) + ревизия exit gates M1–M7 — 2026-11-24

- **Editor-cycle 3D замкнут без нового кода** — механика `begin_play`/`end_play` (M4-10) не зависит от 2D/3D, поэтому срез состоит из **доказательного теста** [world3d.rs](../../crates/luxury-runtime/src/world3d/mod.rs) `gui_authoring_play_freeze_and_resume_form_a_closed_3d_editor_cycle`: `Actor::Gui` авторит уровень двумя undoable batch (открытие + Player/Floor, затем Goal) → `begin_play` → **все четыре вида 3D-правок** (`SetScene3D`, `CreateBody3D`, `DeleteTrigger3D`, `DeleteBody3D`) → `PLAY_ACTIVE` → `PlaySession.documents().scene.scene3d` → `World3D::from_scene` → реально играет до `Won` (76 тиков) → authoring byte-identical (`scene == authored`, revision 2, undo_depth 2) → `end_play` возвращает ровно authored → редактирование продолжается (`SetTrigger3D` двигает цель на x=6) → **вторая play-сессия из отредактированного документа выигрывает ровно за 126 тиков = 76 + 50** (4 м/с · 10 мс = 0.04 м/тик; цель на 2 м дальше → ровно 50 тиков — play-путь честно читает правку) → undo-цепочка edit → goal batch → открытие → `scene3d == None` (revision 6).
- **Ревизия exit gates M1–M7 по QUALITY** — [QUALITY › Сверка exit gates M1–M7](./QUALITY.md#сверка-exit-gates-m1m7-2026-11-24-раунд-36): построчная таблица (gate → verified / implemented-unverified / blocked → срез → блокатор). Вывод: **ни один milestone M1–M7 не закрыт по exit gate**; verified: M2 (Windows CPU), M4 gateway+MCP mutations 2D/3D (in-process), M6 как решение; остальное — CPU проверено, GPU/Linux/UI/audio/glTF — внешние блокеры. Устаревшие шапки ROADMAP («M4–M9 planned») и QUALITY («на 2026-11-21 только read-only MCP») приведены к фактам; матрица gates QUALITY дополнена примечаниями M4/M7. Ссылки: 13 файлов, 272 local links PASS.
- Проверка (Windows CPU): `./tools/build.ps1 -Action verify` — см. итог ниже; **151 passed + 2 ignored = 153 tests** (+2 за раунд: editor-cycle 3D, EOF-during-handler), 0 failed, Clippy/fmt/check PASS, headless 11 ticks. Target: **4 433 021 010 bytes (4,129 GiB)**. Lockfile без изменений.
- **Граница прототипа зафиксирована явно**: путь «проект → редактор/MCP → сохранение → standalone» существует и проверен для 2D и 3D **на уровне engine-owned gateway + in-process MCP-адаптера + CPU-harness**; не проверен как пользовательский путь без редактора-UI и без GPU. Это не 1.0 и не заявляется.
- Следующий срез: внутренних CPU-задач, двигающих gates без новых зависимостей, не осталось; остаются (а) без внешних блокеров: EOF-during-handler сценарий (MCP transport); матрица accessibility опубликована выше; (б) внешние блокеры — Linux-хост, GPU-acceptance, offline-крейты `egui`/`gltf`/`rapier3d`.
- **Accessibility-матрица M5 опубликована** — [ACCESSIBILITY.md](./ACCESSIBILITY.md): матрица **ограничений** по терминам QUALITY (verified CPU / не реализовано / не проверено): движение/sprint/pause/restart/mute — keyboard verified CPU; text_scale/volume — verified CPU; gamepad — **не реализовано** (`gilrs` offline); runtime menus — **не реализовано**; `reduced_motion` — поле есть, поведения нет (нет потребителя); DPI-визуал/контраст/audio-слухом — **не проверено**. Gate M5 остаётся открытым — матрица теперь честная, не заявление «доступно».

## M4-11 / ADR-020: egui 0.31.1 headless editor spike — UI spike РАЗБЛОКИРОВАН (блокер был ошибкой наблюдения) — 2026-11-24

- **Исправление ошибки раунда 36.** «UI spike заблокирован offline» было выводом по отсутствию распакованных `src/`; перепроверка кэша `.crate`-архивов показала `egui`/`egui-wgpu`/`egui-winit`/`eframe 0.31.1` в наличии, изолированный probe resolve + `cargo check --offline` прошли (36 с, 0 warnings). Урок зафиксирован в ADR-020: блокеры проверяются по всем уровням кэша, а не по одному каталогу. По ходу probe один раз выполнился в workspace без `workdir` (моя ошибка): lockfile переписан канонически (339 пакетов, egui-пакетов в нём не было), `cargo metadata --locked` подтвердил согласованность с манифестами; probe-каталоги и 403 МБ probe-target удалены.
- **Spike `examples/egui-spike`** ([main.rs](../../apps/editor/src/main.rs), bin-crate в workspace, не production): `UiModel` — hierarchy (`selectable_label`) + inspector (`TextEdit` имени, три `TextEdit` translation, кнопка Undo); `frame()` на `egui::Context` **без окна** (`begin_pass`/`end_pass`, синтетический `RawInput`, `FontDefinitions::default()` — без шрифтов все galley имеют нулевой rect и клик невозможен); действия `UiAction::{Rename,SetTransform,Undo}` применяет **только** `CommandGateway` как `Actor::Gui` — каждая undoable batch с idempotency key; UI сцену не трогает. Тесты (3 passed) на реальном layout (позиции из `TextShape.pos`): click-select → rename (Enter) → revision 1 → Undo → имя возвращено (revision 2); translation → `SetTransform` (клик внутри цифры ставит caret: «0»+«5» = «50» — наблюдаемое поведение egui, не select-all); нечисловой ввод не становится командой; без selection и во время play — ноль команд, прямое действие в play → `PlayActive` от gateway. Immediate-mode факт: selection читается в начале кадра — inspector показывает выбор со следующего кадра; Enter в `TextEdit` съедается полем и снимает фокус → `lost_focus` — сигнал коммита.
- **Зависимости**: `egui =0.31.1` (`default-features=false`, `features=["default_fonts"]`) — MIT OR Apache-2.0, MSRV 1.81; normal closure headless **89 пакетов, без wgpu/winit/accesskit**; lockfile **339 → 350** (+10 egui-семейство). Debug rlib egui ≈17,9 МБ + epaint ≈6,9 МБ. `eframe`/`egui-wgpu`/`egui-winit` не приняты: probe-resolve выбирает `wgpu 24.0.5`, workspace pinned на `wgpu =29.0.4`. [ADR-020](../architecture/ADR.md#adr-020--egui-0311-как-редакторский-ui-поверх-command-gateway-accepted-headless-spike-2026-11-24), [DEPENDENCIES](../architecture/DEPENDENCIES.md#editor-ui-evaluation-adr-020-2026-11-24).
- Проверка: `cargo test --offline --locked -p luxury-egui-spike` 3 passed; `cargo clippy --workspace --all-targets -- -D warnings` clean; полный `./tools/build.ps1 -Action verify` PASS — **154 passed + 2 ignored = 156 tests** (+3), 0 failed, fmt/check/Clippy PASS, headless 11 ticks. Lockfile 339 → 350 (+10 egui-семейство; production-пины без изменений). Target: **5 367 828 433 bytes (5,0 GiB)** — +934 МБ за раунд: изменение lockfile пересобрало весь test profile; до warning-порога 8 GiB запас ~3 GiB, очистка не требуется и не выполнялась. **Не проверено и не заявляется**: окно/рендер egui (GPU, desktop занят), DPI/шрифты на экране, Linux, release-профиль, viewport, интерактивный save/reopen UI. Exit gate M4 по-прежнему открыт: теперь не из-за отсутствия UI-стека, а из-за GPU/viewport-проверки.
- **M4-12 (раунд 38): UI save/reopen-цикл доказан headless на реальном проекте** — `UiAction::Save` + кнопка Save (enabled ⇔ dirty ∧ ¬play); `apply` → `gateway.save(Actor::Gui, …)` через saver, привязанный к открытому проекту. Тест `ui_save_reopen_round_trips_through_the_owner_lock`: копия sprite-project → `ProjectOwner::try_acquire → into_gateway` (второй acquire → `is_err`, lock жив) → UI rename → dirty → Save → `persisted_revision == revision`, dirty cleared → на clean-документе Save disabled, клик — no action → `drop(gateway)` освобождает lock → повторный acquire → `into_gateway` видит **сохранённое** имя, `revision 0`, `dirty false`. Факты egui 0.31, проверенные по `builder.rs`: **Ctrl+A select-all отсутствует** (COMMAND-биндинги — только undo/redo/cut/copy/paste), поэтому пользователь заменяет значение удалением; тест очищает буфер сфокусированного поля. `egui-wgpu 0.31.1` требует `wgpu =24.0.0` (caret) — с pinned `wgpu =29.0.4` **несовместим**; окно редактора остаётся заблокированным до появления egui под wgpu 29 (или отдельного ADR на даунгрейд, который не обоснован). Перепроверка кэша по архивам: `gltf`/`rapier3d`/`parry3d`/`nalgebra`/`gilrs`/`mlua`/`xinput`/`sdl2` — **действительно отсутствуют**.

## Раунд 39: GPU-проверки без окна — ложная предпосылка «GPU заблокирован» снята; M1-06 и M7-09 — 2026-11-24

- **Пересмотр блокера.** «GPU недоступен, desktop занят» смешивало два разных факта: окно на экране (действительно запрещено — Computer Use) и **использование GPU без окна**. wgpu создаёт устройство через `Instance::new_without_display_handle()` и рендерит в offscreen-текстуру с readback — без surface, без окна, без фокуса, без кадра на экране, миллисекунды фонового времени. Такой путь уже существовал в `sprite_gpu_test.rs` как `#[ignore]`, но никогда не запускался. Запущен явно.
- **M1-06: GPU smoke реально выполнен.** Scope: sprite pipeline. ОС: Windows 10.0.26100 (host). CPU/GPU: NVIDIA GeForce RTX 3060 (DiscreteGpu, PCI 0000:01:00.0). Команда: `set LUXURY_TEST_BACKEND=<dx12|vulkan> && cargo test --offline --locked -p luxury-render --lib sprite_pixels_orientation -- --ignored`. Результат **PASS на обоих**: DX12 driver 32.0.16.2101 (1,11 с), Vulkan driver 621.01 (0,68 с); 6 контрольных пикселей (ориентация, sRGB-декод, alpha-blend, paint order) в допуске ≤2/255. **Не проверено:** окно/present/swap chain, другие GPU/драйверы, Linux, release-профиль.
- **Новый публичный API `luxury_render::render_to_buffer(device, queue, scene, camera, FrameSize, clear) -> io::Result<Vec<u8>>`** ([offscreen.rs](../../crates/luxury-render/src/offscreen.rs)): окно-независимый рендер `SpriteScene` в RGBA8 (top-row first, tightly packed), `FrameSize` 1..=16384, 256-байтный pitch, таймаут 5 с вместо зависания. Три GPU-теста (sprite, scene3d, player e2e) переиспользуют его вместо ~100 строк дублированного wgpu-кода.
- **M7-09: первый 3D-кадр на GPU.** `luxury_render::scene3d_quads(boxes, aspect, project)` ([scene3d.rs](../../crates/luxury-render/src/scene3d.rs)): CPU-проекция 6 граней каждого AABB через замыкание-проектор, painter-order back-to-front по глубине, flat-shade «фара» (без depth buffer, без PBR, без теней, без glTF — задокументированная граница); грань с любым углом вне frustum пропускается целиком (без clipping). `World3D::bodies()` — read-only итератор для presentation. Player integration-тест [scene3d_render.rs](../../apps/player/tests/scene3d_render.rs): **authored `Scene3D`-документ → `World3D::from_scene` → authored-камера `view_projection` → `project_point` → `scene3d_quads` → `render_to_buffer` → пиксели. PASS на DX12 и Vulkan, пиксели идентичны:** персонаж красный `[196,104,66]` в центре; после 20 тиков × 16 мс × 5 м/с силуэт 36→52, в центре остаётся дальняя стена `[149,155,167]`. CPU-тесты (2): 12 граней, задняя стена рисуется раньше персонажа, без камеры кадра нет, движение смещает силуэт. Привязка живёт в тесте, а не в production-player (окна/viewport нет — нет мёртвого кода).
- **Факты, проверенные по ходу:** спрайт-pipeline — linear-light с sRGB-таргетом: unit tint над белым texel читается как **196**, не 255 (тот же отклик, что и в старом спрайт-тесте); мои первые ожидания «255» были учебниковыми, а не фактом пайплайна. Первая сцена была сконструирована неудачно (оба ящика имели одинаковую видимую полуширину в NDC — синий полностью скрыт); dump средней строки показал это прямо, сцена исправлена. Ошибка знака view-depth (`-dot(d, forward)` при `forward` от глаза к цели) дала 0 quads — найдена по dump.
- **Зависимости:** `wgpu =29.0.4` добавлен как **dev-dependency** `luxury-player` (уже в closure, production-зависимости без изменений); lockfile 350 пакетов без изменений. `luxury_runtime` публично re-export `glam::Vec3` (тип уже в сигнатуре `project_point`), hosts не зависят от `glam` напрямую.
- Проверка (раунд 39): `./tools/build.ps1 -Action verify` PASS — **162 passed + 4 ignored = 166 tests** (+7), 0 failed, Clippy/fmt/check PASS по workspace. 4 ignored = 3 GPU (все три явно выполнены PASS на DX12+Vulkan в этом раунде) + 1 subprocess-helper. Target: **5 716 786 265 bytes (5,32 GiB)**; запас до warning 8 GiB ≈2,7 GiB.

## M7-10 (раунд 40): depth buffer для 3D-pass — кадр не зависит от порядка граней; доказано на GPU — 2026-11-24

- **Проблема.** M7-09 рисовал AABB painter-order по средней глубине грани. Это ломается на пересекающихся и наклонных телах: дальняя грань, поданная позже, закрывает ближнюю. Спрайт-pass имел `depth_stencil: None`, а `SpriteQuad.corners[i][2]` (z) вообще отбрасывался в vertex buffer.
- **Реализация.** Vertex layout `x,y,z,u,v,rgba` (stride 32 → 36); WGSL пишет `xyz.z` в `position.z`. `SpriteBatch::new_depth` — pipeline с `Depth32Float`, `depth_compare: Less`, `depth_write_enabled` (wgpu 29: `Option<bool>`/`Option<CompareFunction>`, поле дескриптора — `depth_stencil_attachment`). `SpriteBatch::new` (2D sprites, overlay, windowed `Renderer`) — без depth, поведение не изменилось; overlay пишет инертный `z = 0.5`. `render_to_buffer` получил `Depth::{None, Test}`; `Test` добавляет очищенный (`1.0`) depth-attachment. `scene3d_quads` сохраняет NDC-depth каждого угла в `corners[i][2]`; back-to-front сортировка остаётся для depth-less callers.
- **Доказательство на GPU** (`scene3d_frame_persists_perspective_depth_and_paint_order_on_gpu`, DX12 + Vulkan, RTX 3060): (1) `depth_tested == painted` для правильного порядка; (2) **`reversed_depth_tested == depth_tested`** — кадр пиксельно идентичен при подаче граней в обратном порядке; (3) контроль **`reversed_painted != painted`** — без depth та же инверсия меняет кадр. Три assert вместе исключают «повезло с порядком». Sprite pixel-тест без регрессии при новом stride (те же 6 пикселей). Player e2e переведён на `Depth::Test` — те же пиксели (36→52, стена в центре). CPU: quads несут projected depth (min 0.45 / max 0.6 для тестовой сцены, каждый угол в диапазоне).
- **Найдено по ходу.** Тестовый `fold(f32::MAX, f32::min)` не уменьшал аккумулятор (`f32::min(MAX, x)` = MAX) — ошибка теста, исправлен на замыкание; второй инвариант «все углы грани имеют равную depth» был **неверен** для X/Y-граней (они охватывают диапазон z коробки — именно их и разрешает per-pixel интерполяция), заменён на проверку диапазона.
- Проверка (раунд 40): `./tools/build.ps1 -Action verify` PASS — **163 passed + 4 ignored = 167** (+1), Clippy/fmt/check PASS; 3 GPU-теста явно PASS на DX12+Vulkan. Target: **5 717 912 488 bytes (5,33 GiB)**. Lockfile 350 без изменений.

## M3-11 (раунд 41): настоящая 2D-игра на GPU без окна; overlay в offscreen; FrameRequest API; known issue Vulkan — 2026-11-24

- **Игровой кадр на GPU.** Integration-тест [game_frame_gpu.rs](../../apps/player/tests/game_frame_gpu.rs): standalone `samples/collect-project` → `load_project` → `RuntimeWorld::from_project` → `texture_catalog` (та же таблица слотов, что `PlaySession`) → `RuntimeRunner` → **follow-камера** → `render_to_buffer`. PASS на DX12 и Vulkan, пиксели идентичны: игрок в центре `[32,32]` до и после движения (камера следует), 64 кадра × 16 мс → 101 тик → `Won`, обе цели собраны (`goals_collected: 2`), кадр изменился (мир проскроллился под игроком), 253 → 317 освещённых пикселей. Это M3 «playable loop доходит до пикселей», а не только CPU `--simulate-game`.
- **API `render_to_buffer(device, queue, FrameRequest)`** ([offscreen.rs](../../crates/luxury-render/src/offscreen.rs)): Clippy `too_many_arguments` на 8 позиционных параметрах был прав — заменено на `FrameRequest { scene, camera, size, clear, depth, overlay }` с билдерами `with_depth`/`with_overlay`. `overlay: Option<&OverlayScene>` рисуется после спрайтов в том же pass (`OverlayBatch::prepare/draw`), ровно как windowed `Renderer`. `SpriteTexture` получил `Clone` (повторные рендеры одной сцены). Все 4 GPU-теста переведены на `FrameRequest`.
- **Known issue — flaky `0xC0000005` (Vulkan, Windows).** Один запуск `cargo test -p luxury-render --lib -- --ignored` (два GPU-теста параллельно в одном процессе, каждый создаёт свой `wgpu::Instance`) завершился access violation **после** прохождения sprite-теста, т.е. на `scene3d` (5 рендеров в одном тесте). Последующие **5/5** запусков чисты (3 параллельных, 2 последовательных); DX12 — чисто всегда. Не устойчивый сбой и не замолченный PASS: фиксируется как известная нестабильность драйвера/validation при одновременном создании инстансов/teardown в одном процессе. Митигация для gate-запусков — `--test-threads=1`; воспроизводимость 1 из ~10. Не проверено на других драйверах/GPU.
- Проверка (раунд 41): `./tools/build.ps1 -Action verify` PASS — **163 passed + 5 ignored = 168**, 0 failed, Clippy/fmt/check PASS. 5 ignored = **4 GPU** (все четыре явно выполнены PASS на DX12 + Vulkan в этом раунде) + 1 subprocess-helper. Target: **5 752 813 157 bytes (5,36 GiB)**. Lockfile 350 без изменений.

## M3-12 (раунд 42): HUD, pause и restart на GPU-пикселях; player стал lib+bin — 2026-11-24

- **Разблокировка.** `play.rs` и `hud.rs` были модулями бинарника и недоступны integration-тестам. Пакет `luxury-player` теперь **lib + bin** ([apps/player/src/lib.rs](../../apps/player/src/lib.rs): `pub mod hud; pub mod play;`), `main.rs` использует `luxury_player::{hud, play}` — код не дублируется. `PlaySession` получил `texture_table()` (пиксели catalog в порядке слотов) — бинарник и headless-тесты заливают одну и ту же таблицу.
- **Полный кадр игры на GPU** ([game_frame_gpu.rs](../../apps/player/tests/game_frame_gpu.rs), 512×288, DX12 + Vulkan, **пиксели идентичны**): мир через `PlaySession::frame()` + HUD через `hud::build_quads`/`initial_scene` → `FrameRequest::with_overlay`. Playing: 39 overlay-quads (панель, top line, hint), 18 391 lit. **Pause:** баннер добавляет quads, `hud.paused = true`, за 50 мс advance тик не растёт. **Win:** 64 кадра → `Won`, 61 quads, 25 959 lit, баннер перекрывает центр. **Mute:** «MUTED» длиннее «MUTE» на глиф → ровно +1 quad, пиксели отличаются. **Restart:** `Playing`, 0/2, баннера нет, кадр **байт-в-байт равен стартовому**.
- **Найдено по ходу.** Ожидание «mute не меняет число quads» было моим, а не продукта: подсказка реально длиннее на глиф. Исправлен тест, не код. Play-тесты теперь исполняются в обоих harness (lib и bin) — ожидаемо для lib+bin, счётчик тестов это отражает.
- Проверка (раунд 42): `./tools/build.ps1 -Action verify` PASS — **163 passed + 5 ignored = 168**, 0 failed, Clippy/fmt/check PASS. 5 ignored = 4 GPU (все явно PASS на DX12 + Vulkan) + 1 helper. Target: **5 867 026 652 bytes (5,46 GiB)** (+115 MiB: lib-таргет player). Lockfile 350.

## M5-03 (раунд 43): GPU-тест нашёл дефект доступности — text_scale не работал на кадрах < 720 px; исправлен и доказан пикселями — 2026-11-24

- **Дефект (найден GPU-тестом, не CPU).** `hud::build_quads` считал `scale = (h/270 · text_scale).clamp(2.0, 5.0).round()`. Нижняя граница 2.0 съедала настройку на любом кадре высотой < 720 px: на 512×288 значения 0.75 / 1.0 / 2.0 давали **одинаковый** текст 27 px — accessibility-настройка молча ничего не делала на маленьких окнах. CPU-тест макета (`text_scale_enlarges_hud_but_never_leaves_the_window`) проверял только 960×540, где `h/270 = 2` и разница видна лишь между 1.0 и 2.0.
- **Исправление.** Граница `1..=5` (floor 1 = минимально читаемый 7 px глиф, ceiling 5 = защита от выхода за кадр), scale остаётся целочисленным ради чётких глифов. Следствие задокументировано: на коротком кадре 0.75 и 1.0 совпадают (оба 1 px на строку текселя), различаются на более высоких. Добавлен CPU-тест `text_scale_takes_effect_on_small_frames` (512×288 / 960×540 / 1280×720: 2.0 > 1.0 везде, 0.75 ≤ 1.0, совпадение 0.75/1.0 только там, где его даёт целочисленный scale, rect в кадре) — на старом коде падает.
- **GPU-доказательство** ([hud_scaling_gpu.rs](../../apps/player/tests/hud_scaling_gpu.rs), DX12 + Vulkan, **пиксели идентичны**), тот же `PlayerSettings` через файл (save→load для каждого scale): **512×288:** 0.75 → 14 px, 1.0 → 14 px (совпадают, как задокументировано), **2.0 → 27 px** (до исправления было 27/27/27). **1280×720:** 0.75 → 27, 1.0 → 41, **2.0 → 68 px** — все три различимы, панель внутри кадра с отступом 12 px. `text_scale: 2.5` отклонён загрузчиком; NaN → кадр байт-в-байт равен scale 1.0.
- `settings` перенесён в lib `luxury-player` (тот же паттерн, что `play`/`hud`), чтобы тест грузил реальные настройки через `PlayerSettings::load`.
- Проверка (раунд 43): `./tools/build.ps1 -Action verify` PASS — **164 passed + 6 ignored = 170**, 0 failed, Clippy/fmt/check PASS. 6 ignored = **5 GPU** (все явно PASS на DX12 + Vulkan) + 1 helper. Target: **5 902 831 958 bytes (5,50 GiB)**. Lockfile 350.

## M7-11 (раунд 44): clip граней у near-плоскости — бокс, проходящий сквозь камеру, обрезается, а не исчезает; GPU-доказано — 2026-11-24

- **Дефект.** `scene3d_quads` (NDC-путь) пропускал грань целиком, если любой угол вне frustum (`project_point → None`). Бокс, частично зашедший за камеру или за боковую плоскость, **исчезал целиком** — на GPU-тесте NDC-путь дал 0 quads / 0 пикселей для бокса, стоящего прямо перед камерой.
- **Реализация** ([scene3d.rs](../../crates/luxury-render/src/scene3d.rs)): `clip_to_frustum` — Sutherland–Hodgman в **clip-space** (до перспективного деления) по 6 плоскостям `|x| ≤ w`, `|y| ≤ w`, `0 ≤ z ≤ w` (glam `perspective_rh`, depth 0..1); near-плоскость первой — после неё все вершины имеют `w ≥ near > 0`, и боковые плоскости не интерполируют через `w = 0`. `CLIP_EPSILON = 1e-5`: точка **ровно на** плоскости приходит с шумом в несколько ulp (near давал `z = −0.0000x`) и не должна классифицироваться как outside — иначе грань, лежащая на плоскости, вырезается целиком. `polygon_quads` — fan-триангуляция, один sprite-quad на треугольник (4-й угол = 3-й, второй треугольник вырожден), per-corner NDC depth сохранён. `scene3d_quads_clipped(boxes, aspect, project_clip)`. Runtime получил `project_clip(view_projection, point) -> [x,y,z,w]` рядом с `project_point`. Player e2e `scene3d_frame` переведён на clip-путь с реальным `view_projection` из runtime.
- **Найдено по ходу.** Мой первый тестовый «straddle» был **непланарным** четырёхугольником (разные z у вершин) — клиппер для него корректно давал пустоту; для граней бокса (планарных) всё точно. Второй контроль («старый путь роняет все грани») был слишком сильным: wholly-visible фронт-грань старый путь рисует правильно — уточнён до «≤ 1 face». Обе ошибки — теста, не продукта.
- **GPU-доказательство** (`near_straddling_box_is_cut_not_dropped_on_gpu`, DX12 + Vulkan, идентичны): бокс `x∈[0.2,1.4], z∈[4.6,5.6]`, камера в `[0,0,5]`. NDC-путь: **0 quads, 0 px** — объект потерян. Clip-путь: 4 quads, 256 px, bbox `x 60..63, y 0..63` — обрезанная боковая грань видна у правого края на всю высоту, левая половина кадра — фон, внутри bbox — красный. Player 3D e2e (персонаж 36→52, стена в центре) — те же пиксели на clip-пути.
- Проверка (раунд 44): `./tools/build.ps1 -Action verify` PASS — **166 passed + 7 ignored = 173**, 0 failed, Clippy/fmt/check PASS. 7 ignored = **6 GPU** (все явно PASS на DX12 + Vulkan) + 1 helper. Target: **5 904 821 645 bytes (5,50 GiB)**. Lockfile 350.

## M7-12 (раунд 45): backface culling — в 3 раза меньше quads, 0 изменённых пикселей; winding-подход оказался неверным — 2026-11-25

- **Реализация.** `scene3d_quads_clipped(…, Backfaces::{Draw, Cull { eye }})`: `Cull` отбрасывает грань до клипа, если `dot(normal, eye − corner) ≤ 0` в **мировом** пространстве. Player e2e передаёт `eye` из авторской `CameraPose3D`.
- **Найдено по ходу — winding в NDC врёт.** Первая версия culling
а считала знак площади полигона в NDC. CPU-проба по 6 граням бокса с камеры `[0,0,5]`: −Z `+0.099` (front), +Z `−0.148` (back) — корректно, но **обе боковые** ±X/±Y грани дали `+0.012` — обе «front», хотя одна отвёрнута. Причина: грань x = const при камере на оси проецируется в perspective-клин (w различается по z), и знак его площади не связан с ориентацией. Урок зафиксирован в doc-comment: culling — по мировой нормали и eye, не по projected winding.
- **GPU-доказательство** (`backface_culling_keeps_the_frame_and_halves_the_quads_on_gpu`, DX12 + Vulkan, идентичны): сцена из двух боксов, eye `[1.5, 1.0, 5.0]` вне оси. Draw: 24 quads; Cull: **8 quads**; **differing_px = 0**, lit 145 = 145 — кадр пиксельно идентичен, скрытые грани ранее закрывал только depth test. Player 3D e2e на culling-пути — те же пиксели персонажа (36→52).
- **Счётчики bind-тестов обновлены по геометрии.** Камера авторской сцены лежит на оси тел: на оси видна только −Z грань (2 fan-треугольника на тело), после сдвига персонажа вправо добавляется −X грань (4) — `assert_eq!(before, 2)`, `assert_eq!(after, 4)`, инвариант `after ≥ before`.
- Проверка (раунд 45): `./tools/build.ps1 -Action verify` PASS — **166 passed + 8 ignored = 174**, 0 failed, Clippy/fmt/check PASS. 8 ignored = **7 GPU** (все явно PASS на DX12 + Vulkan: 4 render + 3 player) + 1 helper. Target: **5 905 403 489 bytes (5,50 GiB)**. Lockfile 350.

## M7-13 (раунд 46): standalone 3D playable до пикселей — прыжок, ходьба, победа, freeze, restart — 2026-11-25

- **GPU-evidence** ([cube3d_playable_gpu.rs](../../apps/player/tests/cube3d_playable_gpu.rs), 320×180, DX12 + Vulkan, **пиксели идентичны**): `samples/cube3d-project` с диска → `World3D::from_scene` (как `--simulate-game3d`) → authored camera → clip + culling → `render_to_buffer` с depth. **Старт:** персонаж на полу x=0, 10 quads, силуэт x 150..169. **Прыжок:** apex y=2.249 через 100 тиков, тот же экранный x, кадр отличается, после приземления кадр **байт-в-байт равен стартовому**. **Ходьба вправо:** 76 тиков → x=3.04 → `Won`, 1/1 goals, силуэт сместился на **+67 px** (150 → 217). **Freeze:** 30 тиков с input после победы — кадр и x не меняются. **Restart:** `Playing`, 0/1, tick 0, x=0, кадр == стартовый.
- **Найдено по ходу — сценарий, которого в сцене нет.** Первый вариант теста «падение с высоты»: в authored-сцене персонаж **уже стоит** на полу (AABB bottom y=0 на полу, центр y=1), `is_grounded` — результат шага, а не начальное состояние; «падение» дало 0 движения. Заменено на реальную механику — **прыжок**. Второй факт: `jump` срабатывает только если `grounded` установлено **предыдущим** шагом — свежий мир требует один idle-тик. Оба — семантика рантайма, зафиксированы в тесте, а не «подогнаны».
- **Найдено по ходу — детектор цвета.** `is_red` по «низкому зелёному» не находил персонажа: linear tint `[1, 0.25, 0.1]` после sRGB-энкодинга пайплайна ≈ `[196, 110, 75]` (зелёный 110, не <70). Заменён на ratio (`r > 1.4·g`, `g > b`), отличающий красное от серого пола с равными каналами.
- Проверка (раунд 46): `./tools/build.ps1 -Action verify` PASS — **166 passed + 9 ignored = 175**, 0 failed, Clippy/fmt/check PASS. 9 ignored = **8 GPU** (все явно PASS на DX12 + Vulkan: 4 render + 4 player) + 1 helper. Target: **5 937 272 160 bytes (5,53 GiB)**. Lockfile 350.

## M7-14 (раунд 47): HUD-оверлей поверх 3D-кадра — и найденный GPU-тестом продуктовый баг overlay×depth — 2026-11-25

- **Продуктовый баг, найденный тестом.** Первая же попытка рендерить 3D-кадр (`Depth::Test`) вместе с HUD-оверлеем упала в **wgpu validation**: `Render pipeline targets are incompatible with render pass … RenderPass uses Depth32Float but the "Luxury overlay pipeline" uses format None`. Overlay-pipeline всегда создавался без depth-формата. До сих пор это не всплывало только потому, что HUD-тесты (2D) шли без depth, а 3D-тесты — без overlay; в окне с 3D-viewport комбинация валилась бы на первом кадре.
- **Исправление** ([sprite.rs](../../crates/luxury-render/src/sprite.rs), [offscreen.rs](../../crates/luxury-render/src/offscreen.rs)): `DepthMode::{None, Test, Overlay}` вместо `bool`. `Overlay` — pipeline объявляет `Depth32Float` (совместим с pass), но `depth_compare: Always`, `depth_write_enabled: false`: UI рисуется после depth-теста мира, не читая и не пишя глубину. `OverlayBatch::new_over_depth(..)`; `render_to_buffer` выбирает по `request.depth`. Оконный `set_overlay` (2D) не изменился.
- **HUD для 3D без дублирования.** `hud::from_3d(&GameHud3D, step, paused) -> PlayHud`: тот же `build_quads`/`banner_lines`, что у 2D-игры; `elapsed = step × tick` (время принадлежит рантайму, HUD только форматирует), `goals_remaining` через `saturating_sub`. CPU-тест `three_dimensional_run_maps_onto_the_shared_hud` (счётчики, таймер, pause/win/lose-баннеры, corrupt-снапшот).
- **GPU-доказательство** (в `cube3d_playable_gpu.rs`, DX12 + Vulkan, пиксели идентичны, 320×180): **старт** — 425 белых px текста `GOALS 0/1  TIME 00:00.0` (в кадре без HUD — 0 белых), зелёного 0; **пауза** — меняется ровно 4864 px, bbox `(84,74)..(235,105)` — центрированный бокс 152×32, resume == стартовый HUD-кадр байт-в-байт; **Win** — 227 зелёных px (в голом won-кадре 0), белый текст 425 → 574, HUD покрывает центр; победа при paused-сессии показывает **Win, не PAUSED**; **restart** — HUD-кадр == стартовый.
- **Найдено по ходу — цветовые детекторы врут.** Мои `is_blue`/`is_green`-пороги: (1) `u8 + 30` переполнялся на белом тексте (debug-паника); (2) «синий» детектор находил 2620 px **в кадре без баннера** — пол в cube3d имеет tint `[0.55, 0.6, 0.7]`, то есть сам голубоватый. Баннеры теперь распознаются **разностью кадров** одного состояния мира (bbox в центре), цвет — только вспомогательно, с контролем «в голом кадре 0».
- Проверка (раунд 47): `./tools/build.ps1 -Action verify` PASS — **167 passed + 9 ignored = 176**, 0 failed, Clippy/fmt/check PASS. 9 ignored = **8 GPU** (все явно PASS на DX12 + Vulkan: 4 render + 4 player) + 1 helper. Target: **5 937 586 638 bytes (5,53 GiB)**. Lockfile 350.

## M7-15 (раунд 48): wall-стоп и hazard-проигрыш 3D-playable до пикселей; замкнутый цикл правил — 2026-11-25

- **GPU-evidence** ([cube3d_rules_gpu.rs](../../apps/player/tests/cube3d_rules_gpu.rs), 320×180 с HUD, DX12 + Vulkan, пиксели идентичны). Документы строятся в тесте (rule probes), shipped `cube3d-project` остаётся авторской win-сценой.
- **Стена.** Персонаж x=0, стена x=3 (грань 2.5), без триггеров. 150 тиков вправо → **x_max = 2.5000** точно, `Playing` (стена не завершает забег), силуэт 150..169 → **186..210** (+36 px). Ещё 30 тиков «в стену»: меняются ровно **12 px** в bbox `(148,16)..(152,20)` — **одна цифра таймера** в верхней панели; мир под панелью байт-в-байт стабилен. 150 тиков влево → уходит от стены (x_max < 1.5), меняется нижняя половина кадра.
- **Hazard.** Объём `Hazard` на x=2 перед персонажем → 26 тиков, x_max = 1.54 (до стены), **`Lost`**, 0 goals. Красный баннер `GAME OVER`: **3146 px** (на старте 836 красных — сам персонаж, учтено), изменения покрывают центр кадра. 30 тиков с input после проигрыша — x и кадр не меняются. Restart → `Playing`, x_max = 0.5, кадр == стартовый.
- **Найдено по ходу.** Мой инвариант «прижатый к стене кадр стабилен» был слишком сильным: **HUD-таймер тикает**, пока персонаж жмётся в стену (рантайм продолжает счёт — это корректно, забег не окончен). Проверка уточнена до точной семантики: стабильна геометрия мира, меняется только верхняя панель. Не подгонка — инвариант теперь описывает реальное правило.
- Проверка (раунд 48): `./tools/build.ps1 -Action verify` PASS — **167 passed + 11 ignored = 178**, 0 failed, Clippy/fmt/check PASS. 11 ignored = **10 GPU** (все явно PASS на DX12 + Vulkan: 4 render + 6 player) + 1 helper. Target: **5 967 767 994 bytes (5,56 GiB)**. Lockfile 350.

## M7-16 (раунд 49): триггеры 3D видны в кадре — цель как полупрозрачный объём, исчезает при сборе, возвращается при restart — 2026-11-25

- **Пробел.** M7-13…15 замкнули правила 3D-playable, но сама цель в кадре **не рисовалась** — игрок не видел, куда идти.
- **Runtime.** `World3D::triggers() -> impl Iterator<Item = (Uuid, Trigger3D)>` (UUID-порядок, как `bodies()`); `Trigger3D { kind, aabb, active }` уже был. Расширен CPU-тест `goals_collect_win_freeze_and_restart_in_3d`: перечисление совпадает с lookup, цель `active=false` после сбора, `active=true` после restart. Только goals деактивируются — hazard остаётся активным (опасность не «собирается»).
- **Визуализация** (в host-биндингах тестов; production-путь 3D-viewport в окне всё ещё заблокирован): активные объёмы рисуются **после** непрозрачных тел, полупрозрачные (alpha 0.5), двусторонние (`Backfaces::Draw` — видна и задняя грань, эффект кристалла), через тот же alpha-blend pipeline. Goal — жёлтый `[1, 0.9, 0.15]`, hazard — magenta `[0.85, 0.1, 0.6]`: оба отличимы от tint тел (красный персонаж, янтарные динамики, сине-серые статики) и цветов HUD.
- **GPU-доказательство** (DX12 + Vulkan, пиксели идентичны). `cube3d_playable_gpu`: **1001 жёлтый px** на старте (quads 10 → 22 = +12 fan-треугольников объёма), **0 после сбора** (quads → 12), restart == старт байт-в-байт. **Все прежние ассерты без изменений** (силуэт 150..169, +67 px, pause 4864 px, win 227 px) — прозрачная цель не исказила пиксели персонажа. `cube3d_rules_gpu`: hazard **796 magenta px** на старте, **653** после проигрыша в кадре без HUD (персонаж зашёл внутрь и сместил цвет части пикселей), `all active`.
- **Найдено по ходу.** Мой порог «hazard виден после Loss» с HUD дал 126 px вместо >150: **`GAME OVER`-баннер** — непрозрачный на 0.88 прямоугольник в центре кадра, а hazard стоит именно там. Это корректное перекрытие UI, а не пропажа объёма; проверка переведена на кадр без HUD с контролем `active`.
- Проверка (раунд 49): `./tools/build.ps1 -Action verify` PASS — **167 passed + 11 ignored = 178**, 0 failed, Clippy/fmt/check PASS. 11 ignored = **10 GPU** (все явно PASS на DX12 + Vulkan: 4 render + 6 player) + 1 helper. Target: **5 983 041 047 bytes (5,57 GiB)**. Lockfile 350.

## M7-17 (раунд 50): follow-камера 3D с reduced_motion — персонаж держит экранное положение; frame-rate independent easing — 2026-11-25

- **Пробел.** 3D-playable имел только статичную authored-камеру: персонаж уходил к цели на +67 px и на большей дистанции покидал бы кадр.
- **Runtime** ([camera3d.rs](../../crates/luxury-runtime/src/camera3d.rs)): `FollowCamera3D::new(&authored, target, reduced_motion)` — сохраняет authored-offset (eye − target), **стартует ровно на authored-кадре** (включение follow никогда не дёргает вид). `update(target, dt)`: экспоненциальное сглаживание `eye += (goal − eye) · (1 − exp(−FOLLOW_RESPONSE · dt))`, `FOLLOW_RESPONSE = 8 /с` — **frame-rate independent**: 10 тиков × 16 мс == 1 × 160 мс (CPU-тест, расхождение < 1e-4). При `reduced_motion` — snap без easing. Нечисловой `dt`/target игнорируется без NaN. Презентационный тип: симуляция его не читает, authored-документ не меняется.
- **Найдено по ходу — стационарное отставание.** Мой CPU-порог `lag < 1e-3` после 1 с оказался неверным (6 м · exp(−8) = 2.0 мм) — уточнён до точного значения. Важнее GPU: проверка «камера сошлась» **во время ходьбы** провалилась закономерно — easing-камера **всегда** отстаёт от равномерно движущейся цели на `speed / response` (4/8 = 0.5 м), это и есть смысл easing. Измерено: **0.4792 м** (76 тиков, ещё не стационар). Сходимость проверена после остановки цели (< 1e-3 за 1.2 с). Инвариант теперь описывает реальную семантику, а не подогнан.
- **GPU-доказательство** (DX12 + Vulkan, пиксели идентичны, `cube3d_playable_gpu`): **snap (reduced_motion)** — после 60 тиков (x=2.4 в мире) силуэт персонажа `centre=159.5` == стартовому 159.5 **точно**, кадр ≠ старт, мир уехал (> 2000 px изменений). **eased** — после 1 тика дрейф +1 px (160.5), против +67 px у статичной камеры; в конце ease и snap дают одинаковый экранный x (±2). Follow-кадр на старте == authored-кадр байт-в-байт.
- Проверка (раунд 50): `./tools/build.ps1 -Action verify` PASS — **171 passed + 11 ignored = 182**, 0 failed, Clippy/fmt/check PASS. 11 ignored = **10 GPU** (все явно PASS на DX12 + Vulkan: 4 render + 6 player) + 1 helper. Target: **5 983 382 717 bytes (5,57 GiB)**. Lockfile 350.

## M7-18 (раунд 51): glTF 2.0 static subset — импортёр, проектный путь и MCP `assets.list` (ROADMAP M7 п.2) — 2026-11-25

- **Сверка с ROADMAP перед срезом.** После пяти GPU-срезов перечитан M7: п.2 «статический mesh, transforms и texture; неподдерживаемое диагностировать, не импортировать молча» — **обязательный** и не требующий крейта `gltf`/`rapier`/`nalgebra`. Блокер «glTF нет в кэше» сузился до skin/animation (п.5–6) и PBR/shadow (п.3–4).
- **Новый крейт `luxury-assets`** (был пустой заготовкой; [gltf.rs](../../crates/luxury-assets/src/gltf/mod.rs)): `load_gltf(json, base_dir)` / `load_gltf_with(json, read)` — host-ридер, импортёр сам файлов не читает. Подмножество: `asset.version 2.0`, `.bin` через относительный uri, dense accessors FLOAT/USHORT/UINT, primitives mode 4 c POSITION/NORMAL/TEXCOORD_0 + indices, nodes TRS или column-major `matrix` + children, scenes, world-матрицы (parent · local), baseColorTexture → textures → images (PNG). **Всё остальное — `Unsupported` с именем поля**: skins, animations, cameras, Draco, extensionsRequired, mode≠4, morph targets, COLOR_0/иные атрибуты, sparse, data:-URI, GLB-чанки, shared nodes (легальный glTF, требует instancing). `Malformed` для структуры (выход за bufferView, индексы, циклы, NaN/микс matrix+TRS), `TooLarge` (JSON 16 MiB, буфер 64 MiB, 1M вершин / 3M индексов). URI с `..`/абсолютные отклоняются. Зависимости — только уже закэшированные `serde_json`/`serde`/`glam`/`image`; lockfile: 350 → 351 пакет ровно (+`luxury-assets`), ни одной новой внешней версии.
- **Проектный путь.** `load_project` импортирует каждый `.gltf`-ассет манифеста и отдаёт `LoadedProject.models: Vec<ModelAsset>`; вне подмножества — **ошибка загрузки проекта** с диагнозом (`Asset X is not importable: GLTF_UNSUPPORTED skins`), не пустая модель. Capability-загрузчик (MCP-путь) делает то же через handle-relative `open_regular`/`read_bounded` — `.bin`/`.png` глTF-файла проходят ту же политику путей и размера, отдельного `fs::read` нет. `CommandGateway` хранит `models` read-only (не участвуют в revisions/undo).
- **MCP `assets.list`** (контракт SPEC:121, ранее «не объявлен»): `{session_id} + kind? (texture|mesh) + cursor/limit` → `{catalog_revision, items[{asset_id, kind, name, status, mesh?}], next_cursor}`; mesh-сводка `gltf-2.0-static` (root/node/mesh/vertex/triangle/image counts). Только `session_id`-scope, baseline `project.read`. **Пути никогда не уходят в wire** (только file stem). Cursor привязан к session + kind + revision; чужая session → `WRONG_SESSION`, неизвестный kind → `VALIDATION_ERROR`. Каталог: 5 tools read-only (7 → 8 с мутациями).
- **Sample** `samples/gltf-triangle-project`: manifest (schema 1) + `assets/triangle.gltf` + `triangle.bin` (102 B) + `color.png` (2×2). Тесты: импортёр 7 (fixture генерируется в тесте), scene 2 (sample грузится и модель импортирована; skinned → явная ошибка), stdio 1 (реальный процесс: mesh 3 вершины/1 треугольник/1 image, `kind: texture` → пусто, `assets/` не встречается в ответе, проект не изменён).
- **Найдено по ходу.** (1) Мой комментарий «+90° вокруг Y» в тесте был неверен — записанная матрица даёт −90° (X → +Z); импортёр прав, ожидание исправлено. (2) JSON не переносит NaN: `1e39` — ошибка парсинга (`GLTF_JSON`), мёртвая проверка удалена, тест фиксирует это. (3) Shared node — это `Unsupported` (легальный формат, нет instancing), не `Malformed`. (4) `image::load_from_memory` на мусоре даёт `Unsupported` (неизвестный формат), а не `Decoding` — добавлена проверка PNG-сигнатуры: битый PNG → `Malformed`, JPEG → `Unsupported`. (5) Sample-manifest вслепую поставил на schema 5 — manifest всегда версия 1 (версия сцены отдельная); починил по факту.
- Проверка (раунд 51): `./tools/build.ps1 -Action verify` PASS — **181 passed + 11 ignored = 192**, 0 failed, Clippy/fmt/check PASS. 11 ignored = **10 GPU** (все явно PASS на DX12 + Vulkan) + 1 helper. Target: **6 577 582 145 bytes (6,13 GiB)** (+0,6 GiB — новый крейт и ребилд зависимых; warning 8 GiB). Lockfile 351.
- **Граница.** Импортёр — CPU: **меш ещё не рендерится** (рендер-крейт умеет только спрайты/боксы; нужен mesh-pass с vertex/index буферами — следующий срез glTF). Skin/animation (M7 п.5–6), PBR/shadow (п.3–4), GLB, Draco, `.glb` — `Unsupported` явно. `assets.list` реализует kind `texture|mesh`; `material|audio|scene` отклоняются closed-enum. Ассеты не редактируются и не входят в revision. Offscreen/окно и Linux — прежние блокеры.
- **Граница.** Follow-камера — тип рантайма, **подключён в host-биндинги тестов**; в оконном 3D-viewport (заблокирован) его ещё нет — при подключении передавать `settings.reduced_motion`. Follow по y при прыжке следует тем же правилом (CPU покрывает target с Δy), на GPU прыжок с follow не проверялся. Нет collision-выталкивания камеры из стен, zoom, dead-zone. Offscreen, не окно. Нет PBR/теней/glTF. Flaky `0xC0000005` Vulkan (раунд 41) остаётся.
- **Граница.** Прозрачные объёмы **пишут глубину** и не сортируются между собой (два перекрывающихся триггера могут дать порядок-зависимый blend); для одного объёма на кадр верно. Offscreen, не окно. Камера статичная. Нет PBR/теней/glTF. Flaky `0xC0000005` Vulkan (раунд 41) остаётся.
- **Граница.** Offscreen, не окно. Слайд вдоль стены на GPU не проверялся (CPU-тест `sweep_stops_at_wall_and_slides_along_it` покрывает). Hazard-объём в кадре не рисуется (только тела; авторская визуализация триггеров — отдельный срез). Камера статичная. Нет PBR/теней/glTF. Flaky `0xC0000005` Vulkan (раунд 41) остаётся.
- **Граница.** Offscreen, не окно. В 3D-сессии пауза — состояние сессии (шаги не вызываются), рантайм о ней не знает. Камера статичная. Wall-коллизия в GPU-кадре не задействована. `DepthMode::Overlay` не пишет глубину — для вложенных 3D-виджетов с depth этого недостаточно (не требуется). Нет PBR/теней/glTF. Flaky `0xC0000005` Vulkan (раунд 41) остаётся.
- **Граница.** Это offscreen-кадры, не окно; HUD для 3D-playable в кадре нет (2D HUD привязан к `GameHud`; 3D HUD `GameHud3D` существует, но overlay для него не построен — следующий срез). Камера статичная (follow-камеры для 3D нет). Wall-коллизия в GPU-тесте не задействована (персонаж идёт к цели до стены x=8) — CPU-тест `--simulate-game3d` её покрывает. Нет PBR/теней/glTF. Flaky `0xC0000005` Vulkan (раунд 41) остаётся.
- **Граница.** Culling верен для **замкнутых выпуклых** тел с наружными нормалями (AABB); для открытых/двусторонних поверхностей нужен `Draw`. Экономия — draw-инстансы в одном batch (CPU vertex build), а не draw calls; GPU-время не замерялось. Нет PBR/теней/glTF; окно не проверено. Flaky `0xC0000005` Vulkan (раунд 41) остаётся.
- **Граница.** Clip точен для **планарных** граней (все грани AABB); произвольные непланарные полигоны не поддерживаются. No backface culling — невидимые грани рисуются и закрываются depth. No PBR/теней/glTF. Окно не проверено. Fan-триангуляция даёт 2 quads на грань вместо 1 (x2 число draw-инстансов в одном batch) — приемлемо для прототипа, замерено не было.
- **Граница.** Проверены два размера кадра и три значения scale; реальные DPI монитора (Windows scaling 125/150 %) не проверены — окно запрещено. `reduced_motion` на HUD не влияет (влияет на camera-smoothing в runtime, CPU-проверено). Screen reader, gamepad-focus на пикселях — не проверены. Flaky `0xC0000005` Vulkan (раунд 41) остаётся.
- **Граница.** Это по-прежнему offscreen-кадры, не окно: swap chain/present/vsync и egui-окно редактора не проверены (desktop занят). HUD на GPU проверен только при scale=1.0 и 512×288; масштабирование/другие размеры (M5) — не проверены на пикселях. Реальное audio-устройство, Linux — не проверены. Known issue flaky `0xC0000005` Vulkan (раунд 41) остаётся.
- **Граница.** HUD на GPU-пикселях не проверен: `hud.rs` — модуль бинарника, а `build_quads` приватного `PlayHud` из integration-теста недоступен; overlay-**путь** теперь есть в `render_to_buffer`, но pixel-evidence HUD — следующий срез (вынести `PlayHud`/`build_quads` в общедоступный модуль или lib-crate player). Окно/present, реальное audio-устройство, Linux — не проверены.
- **Граница.** Depth-путь включён только в offscreen `render_to_buffer`; windowed `Renderer` по-прежнему depth-less (2D). Нет clipping граней на границах frustum, нет PBR/теней/glTF, окно не проверено. Следующий 3D-срез без внешних блокеров: clip граней у near-плоскости (сейчас грань с любым углом вне frustum пропускается целиком) иль headless-захват кадров 2D-игры.
- **Граница.** Окно/present, egui-окно редактора (`egui-wgpu 0.31` ↔ `wgpu 29`), glTF/skinning/PBR/directional shadow/depth buffer, Linux — не проверены или не реализованы; не заявляются. Exit gate M1: GPU-часть закрыта, окно/Linux — нет. M7: 3D-рендер без окна verified, glTF-стек — нет.
- Проверка (раунд 38): `./tools/build.ps1 -Action verify` PASS — **155 passed + 2 ignored = 157 tests** (+1), 0 failed, Clippy/fmt/check PASS. Target: **5 369 387 130 bytes (5,0 GiB)**, lockfile 350 без изменений.
- **Следующий срез при снятии GPU-блокера**: `eframe`-окно с тем же `UiModel` + `egui-wgpu` на `wgpu 29` (сначала probe совместимости), viewport сцены из `luxury-render`. Без GPU: spike-crate можно развивать дальше headless (multi-select, 3D inspector) — но это уже не двигает gate без окна.
- **Accessibility-матрица M5 опубликована** — [ACCESSIBILITY.md](./ACCESSIBILITY.md): матрица **ограничений** по терминам QUALITY (verified CPU / не реализовано / не проверено): движение/sprint/pause/restart/mute — keyboard verified CPU; text_scale/volume — verified CPU; gamepad — **не реализовано** (`gilrs` offline); runtime menus — **не реализовано**; `reduced_motion` — поле есть, поведения нет (нет потребителя); DPI-визуал/контраст/audio-слухом — **не проверено**. Gate M5 остаётся открытым — матрица теперь честная, не заявление «доступно».
- Следующий срез: внутренних CPU-задач, двигающих gates без новых зависимостей, не осталось; остаются (а) без внешних блокеров: EOF-during-handler сценарий (MCP transport); матрица accessibility опубликована выше; (б) внешние блокеры — Linux-хост, GPU-acceptance, offline-крейты `egui`/`gltf`/`rapier3d`.



## Не реализовано / не проверено



- Полный 2D runtime (camera follow-offset, audio asset loading/music, layers/batching/culling/animation), render3D, cooked asset pipeline, editor, physics, runtime UI, scripting.

- Win/lose/restart rules, screen-space bitmap HUD/status overlay, pause/restart/mute keys и generated audio cues реализованы в CPU/render коде, но accessibility/screen-reader и packaged 15-min playable acceptance (с реальным GPU и audio) ещё не выполнены.

- Полный MCP: gateway с mutations/undo/save реализован в `luxury-scene`, но write tools, grants из launch policy, jobs/assets/diagnostics и editor host не экспонированы. Публичный stdio по-прежнему предлагает только `host.info`/`scene.list`/`entity.get`; JSON-примеры полного контракта — спецификация, не исполняемый сервер. Security acceptance gate не пройден.

- Linux build/runtime/GPU, CI на удалённых runners, clean-machine packaging и внешний acceptance.

- Security acceptance MCP/importers, GPU regression, profiling, memory soak. Нельзя переносить успех headless clock tests на эти свойства.

- Автоматическая очистка глобальных caches, OS disk quota, cooked-cache eviction. Wrapper измеряет и останавливает, не удаляет данные.

- Публичная лицензия, repository remote, release публикация; ничего не отправлено/pushed автоматически.



## Следующий инженерный срез




## M7-19 (раунд 52): GPU-рендер импортированного glTF-меша — mesh-pass в offscreen-кадре (M7 п.2 → пиксели) — 2026-11-25

- **Задача.** M7-18 оставил меш на CPU. Здесь тот же sample-проект доведён до пикселей: `load_project` → `StaticModel` → host-биндинг → indexed draw на реальном GPU без окна.
- **Mesh-pass без нового RHI** ([mesh/mod.rs](../../crates/luxury-render/src/mesh/mod.rs)). Вершинный шейдер спрайтов уже projection-free: он получает clip-space `xyz` и применяет uniform `scale/center`. Значит indexed triangle list идёт **через тот же пайплайн**: `QuadBatch` получил `draw_indexed` (set_index_buffer + `draw_indexed`, depth `Less` + write), бюджет vertex-буфера выражен в вершинах (был в quads). `MeshDraw { vertices: Vec<MeshVertex{clip xyz, uv, tint}>, indices }` — публичный тип рендер-крейта, **ничего не знает о glTF**; `render_mesh_to_buffer(MeshFrameRequest{mesh, texture, size, clear})` — depth-attachment обязателен, readback вынесен в общий `read_back` (спрайтовый и mesh-пути делят хвост). Без новых зависимостей (bytemuck не понадобился: индексы пишутся `to_ne_bytes`).
- **Host-биндинг** (в тесте, не в библиотеке — до появления 3D-сцены с мешами): для каждого primitive — `world · position → project_clip → NDC` (z clamp 0..1), normal через world, материал = Lambert `0.4 + 0.6·max(0, n·L)` на base_color_factor × текстура. Это **не PBR** (M7 п.3 заблокирован), а предсказуемая модель для проверки.
- **GPU-доказательство** ([gltf_mesh_gpu.rs](../../apps/player/tests/gltf_mesh_gpu.rs), PASS DX12 и Vulkan, пиксели идентичны до байта): камера 3 м перед треугольником, fov 60°. Центр `[171,84,41]` против текстуры `(200,100,50)` — Lambert от косого света; свет вдоль нормали → **ровно `[200,100,50]`**; покрытие 1326 px и bbox 50×50 — совпадает с расчётом (52 px/м, 0.5 м² ⇒ ~1350 px²); смена света меняет только цвет (coverage равен, diff = 1326); сдвиг камеры на 1.5 м сдвигает меш на 78 px, diff = **ровно 2·1326** (старые и новые пиксели не пересекаются), центр кадра опустел. CPU: 3 теста валидации `MeshDraw` (пустой/65 537 вершин, не-треугольный список, индекс вне диапазона, NaN — каждый со своим текстом; байты вершины = layout спрайтов 36 B).
- **Найдено по ходу.** (1) Камера на центр квадрата `(0.5,0.5)` попала ровно на гипотенузу — центр пуст; look-at на центроид `(1/3,1/3)`. (2) Мой порог «>2000 px» был от площади квадрата, а треугольник — половина: 1326 — верное число. (3) Тест «часть уходит из кадра» неверен: при сдвиге 1.5 м треугольник целиком в поле зрения (~6.1 м) — заменён на «покрытие то же, центр пуст, diff ≥ 2×». (4) `draw(1,[0,0,0])` — валидная вырожденная геометрия, а не ошибка; тест переписан на 0 и 65 537 вершин. (5) Мой парсер totals в конвейере дал ложный `failed=1` при `verify_exit=0` — пересчёт из строк `test result:` отдельной командой: 0 failed.
- Проверка (раунд 52): `./tools/build.ps1 -Action verify` PASS — **184 passed + 12 ignored = 196**, 0 failed, Clippy/fmt/check PASS. 12 ignored = **11 GPU** (render 4 + player 7, все PASS на DX12 + Vulkan) + 1 helper. Target: **6 613 607 537 bytes (6,16 GiB)**. Lockfile не менялся (351).
- **Граница.** Один меш на кадр (`render_mesh_to_buffer` рисует один draw): **перекрытие двух мешей в одном кадре** (depth между ними) не доказано — следующий срез multi-draw в общем pass. Backface culling выключен (`PrimitiveState::default()` → none): двусторонние треугольники рисуются с обеих сторон. Освещение — Lambert на tint, не PBR; normal-matrix при неравномерном scale не применяется. Биндинг живёт в тесте: **3D-сцена ещё не ссылается на ассеты** (`scene3d` знает только боксы) — до schema-связи `body → asset_id` меш не попадает в playable. Skin/animation, тени — прежние блокеры.

## M7-20 (раунд 52, продолжение): ассет в playable — `scene3d` body → asset (schema 6), общий depth-пасс мешей и боксов — 2026-11-25

- **Schema 6.** `Body3DDocument.asset: Option<AssetBinding { asset_id, node }>` (`deny_unknown_fields`, `skip_serializing_if = None` — старые сцены не получают нового ключа). `Scene::validate(manifest)`: `asset_id` обязан быть объявлен в манифесте **и** быть `.gltf` (texture → «must be a .gltf mesh asset»), поле требует `schema_version ≥ 6`; schema 5 без binding валидна как раньше. MCP `scene.apply/create_body3d` принимает `asset` (закрытая подсхема `additionalProperties:false`), gateway переносит его в документ — редактор и MCP идут одним путём. Runtime: `Body3D.asset` копируется из документа; runtime **не резолвит** ассет (не зависит от assets-крейта) — только переносит binding.
- **Host-биндинг — библиотека, не тест** ([scene3d_meshes.rs](../../crates/luxury-runtime/src/scene3d_meshes/mod.rs)): `mesh_frames(world, models, view, aspect, light) -> Result<Vec<MeshFrame>, MeshBindError>`. Узел вписывается в **бокс коллайдера** равномерным масштабом (самая длинная ось узла → shortest full extent бокса: ни одна грань не торчит из своего коллайдера), центрируется и **двигается вместе с телом** (динамические тела берут меш с собой). Нормаль — через world-матрицу узла, Lambert `0.4 + 0.6·max(0,n·L)` на base_color_factor × текстура (нет текстуры → белая). Ошибки именуются, ничего не рисуется молча: `MissingAsset(uuid)`, `NodeWithoutMesh{asset,node}`, `MissingImage{…}`, `Camera(err)`.
- **Общий depth-пасс.** `FrameRequest.meshes: &[MeshFrame]` (+ `with_meshes`): меши рисуются **после** спрайтов в том же pass с тем же `Depth32Float`/`Less` — бокс перед мешом скрывает его, меш перед боксом скрывает бокс, попиксельно. Меши без `Depth::Test` отклоняются (`InvalidInput`: треугольники без depth — порядок draw). `render_to_buffer` и `render_mesh_to_buffer` делят `read_back`.
- **GPU-доказательство** ([scene3d_mesh_playable_gpu.rs](../../apps/player/tests/scene3d_mesh_playable_gpu.rs), PASS DX12+Vulkan, идентичны до байта): сцена с полом, персонажем (бокс) и пропом 1 м³ на z=1.6 (ближе камеры), проп = sample glTF. Prop-бокс vs prop-меш: 1600 px в bbox 40×40 (= 1 м на 4.4 м). **Depth**: кадр «меш без персонажа» vs «без меша» даёт точную маску меша 630 px; в кадре с персонажем **0 из 630** пикселей протекло (`leaked = 0`). Персонаж: за боксом 448 px, за треугольником 1078 (треугольник — половина квадрата, скрывает меньше). Прыжок: апекс 1575 px (скрытая часть вернулась), после приземления кадр **пиксельно равен** стартовому. CPU: 3 теста (биндинг/fit: центрирован, внутри AABB, длины катетов 1 м сохранены; ошибки с uuid/node в тексте; 1 primitive, 3 вершины, indices [0,1,2], tint = factor при свете вдоль нормали).
- **Найдено по ходу.** (1) `scene.list` в MCP-тесте idempotency отправлялся **в одной записи** с 4 `scene.apply` — SDK обслуживает конкурентно, list мог прийти до commit → flaky «1 вместо 2». List теперь отправляется после всех apply-ответов; 12/12 прогонов PASS. (2) Detектор персонажа по hue ловил и текстуру меша `(200,100,50)` — заменён на точный цвет персонажа, взятый из кадра (мода reddish-пикселей, единственный цвет). (3) `(1,0.25,0.1)` линейный — это **`[196,104,66]`** sRGB, а не `[255,64,26]`: порог исправлен по факту. (4) «Меш скрывает больше бокса» — ложная посылка: треугольник меньше квадрата; depth проверяется маской «только меш», а не разностью счётчиков. (5) После 60 тиков прыжка персонаж ещё в воздухе (полёт ~1.02 с) — приземление ждётся по `is_grounded()`. (6) Мой string-replace Rust-кода дважды ломал скобки/строки — восстановлено edit-ом по факту; правило подтверждено: Rust — только через edit после read.
- Проверка (раунд 52, продолжение): `./tools/build.ps1 -Action verify` PASS — **188 passed + 13 ignored = 201**, 0 failed, Clippy/fmt/check PASS. 13 ignored = **12 GPU** (render 4 + player 8, все PASS на DX12 + Vulkan) + 1 helper. Target: **6 841 003 339 bytes (6,37 GiB)**. Lockfile 351 (не менялся).
- **Граница.** Свет — Lambert на tint (не PBR), один направленный свет — параметр host-а, в схеме его нет. Меш **не участвует в физике** (бокс — единственный источник коллизии, по M7 п.7). Backface culling для мешей выключен; один меш = один batch = один pipeline (для десятков мешей — объединить batch). Динамическое тело с asset (персонаж) в GPU-тесте не проверялось — binding переносится, но кадр «персонаж-меш» не снят. Skin/animation, shadow — прежние блокеры. Schema 6 в sample-проектах не используется (sample cube3d остаётся schema 5; gltf-sample сцена без binding).

## M7-21 (раунд 53): свет как поле сцены, динамическое тело несёт меш, sample-проект schema 6 → standalone — 2026-11-25

- **Свет в схеме.** `Scene3D.light: Option<LightDocument { direction }>` (schema 6, `skip_serializing_if`): ненулевой, конечный, нормализуется при загрузке. `World3D.light()` отдаёт единичный вектор; `WORLD3D_INVALID_LIGHT` для нулевого. MCP `set_scene3d.light`: отсутствует — не менять, `null` — убрать, объект — задать (та же семантика, что `camera`), подсхема закрыта; gateway валидирует и поднимает версию до 6. Биндинг: `effective_light(world, view)` — авторский свет, иначе headlight (forward камеры), чтобы сцена без света не была плоской. Параметр `light` из `mesh_frames` убран (сцена — источник истины).
- **Динамическое тело несёт меш** ([scene3d_mesh_playable_gpu.rs](../../apps/player/tests/scene3d_mesh_playable_gpu.rs), `dynamic_body_carries_its_mesh_through_a_jump_on_gpu`, PASS DX12+Vulkan, идентичны): персонаж (динамический бокс 1×2×1) с `asset` → меш вписан в его бокс, бокс не рисуется. Пиксели персонажа = ровно пиксели меша (маска «с мешем» − «без мешей»: 325 px, bbox 25×25). Прыжок: центр тела +1.249 м, bbox поднялся **33 px против расчёта 32.5** (`rise/dist·(H/2)/tan(fov/2)`, dist 6, fov 60°, H 180). Размер силуэта 25→26 px и площадь 325→351 px (+8%) — перспектива (узел повёрнут на 90° вокруг Y, вершины разнесены по z), не изменение fit. Приземление — кадр пиксельно равен старту.
- **Sample → standalone.** `samples/gltf-triangle-project` переведён на schema 6: тело `Sign` с `asset` (triangle.gltf, node 0) и `light (0.3,−0.8,−0.5)`. `--validate-project` PASS (schema=6, assets=1). `--simulate-game3d`: `won`, и новая строка `event=game3d_meshes frames=1 vertices=3 light=Some(Vec3(0.3030, −0.8081, −0.5051))` — биндинг резолвится на пути «проект → standalone» **без GPU**, ошибка биндинга именуется (`--simulate-game3d: … node 7`) и не подменяется пустым успехом. CLI-тесты: положительный и отказ по отсутствующему узлу.
- **Найдено по ходу.** (1) Jump на первом тике игнорируется — персонаж ещё не grounded после `from_scene`; нужен один «settle»-тик (в первом тесте он был). (2) Prop-бокс в сцене персонажа-меша полностью закрывал меш (depth — корректно), `diff = 0` выглядел как «меш не рисуется»; диагностика по clip-координатам вершин (на экране, плоскость перпендикулярна камере) → фикстура, не код. (3) Константа «52 px/м» верна только для 3 м; для 6 м — 26 px/м; проверка переведена на формулу перспективы с фактическим `rise`. (4) Vulkan после паники теста падал access violation в tear-down wgpu — только при панике, при PASS отсутствует. (5) `Option<Option<T>>` без `Result` внутри не имеет `transpose` (для light — простой `map`). (6) Построчный фильтр по `eprintln` съел `}` цикла — снова правка edit-ом. (7) Команда PowerShell с длинными кириллическими строками в одинарных кавычках сломала парсер — блоки документации писать через `write`-файл.
- **MCP schema 6 — wire, read-back, две находки.** `set_scene3d.light` по wire: объект задаёт (читается в `scene3d.list kind=summary`), `null` убирает, отсутствует — не меняет; нулевой вектор, лишнее поле и голый массив → `VALIDATION_ERROR`, батч атомарен (22/22 lib-тестов MCP). **Находка 1 — дефект контракта:** `camera: null` через MCP **никогда не убирал камеру** — `Option::<Option<T>>::deserialize` отображает JSON `null` в `None`, то есть в «отсутствует»; SPEC обещал «null — убрать» с M7-07. Исправлено общим `deserialize_nullable` (camera и light), регрессия — в том же тесте. **Находка 2:** `scene3d.list kind=bodies` не отдавал `asset` — read-only клиент не видел привязку; теперь `asset: {asset_id, node} | null` (ключ всегда есть, output-схема закрыта). Stdio-процесс: sample schema 6 → `Sign.asset = {2f3f1346-…, node 0}`, остальные `null`, свет как в документе (10/10 stdio). Полный verify поймал два allowlist-теста (`mcp_stdio` ключи summary/body) — контракт расширен, ожидания обновлены.
- Проверка (раунд 53): `./tools/build.ps1 -Action verify` PASS — **192 passed + 14 ignored = 206**, 0 failed, fmt/check/clippy PASS. 14 ignored = **13 GPU** (render 4 + player 9, все PASS на DX12 + Vulkan) + 1 helper. Target: **6 845 914 380 bytes (6,38 GiB)**. Lockfile 351.
- **Граница.** Свет один, Lambert, без тени. Меш персонажа в GPU-тесте — треугольник-образец (не персонажная модель): skin/animation по-прежнему заблокированы отсутствием `gltf`-крейта в кэше. Окно/present/egui-редактор — desktop занят. MCP `set_body3d` не перепривязывает `asset` (удалить/создать).
## M7-22 (раунд 54): follow-камера несёт меш через прыжок, ходьба поворачивает меш по направлению движения — 2026-11-25

- **Follow-камера + меш на GPU** ([scene3d_mesh_playable_gpu.rs](../../apps/player/tests/scene3d_mesh_playable_gpu.rs), `follow_camera_keeps_the_character_mesh_in_place_through_a_jump_on_gpu`). Персонаж-меш, follow-камера (`reduced_motion` — snap), прыжок на 0.79 м с обновлением камеры каждый тик. Кадр мира и кадр мешей строятся **от одной камеры** (`FollowCamera3D::view()`), simulation authored-камеру не читает и документ не меняет. Инварианты на пикселях (DX12 и Vulkan дают одинаковые числа): bbox силуэта меша в покое и в воздухе **пиксельно одинаков** — `(147, 78, 171, 102)`, 325 px (snap держит цель ровно); кадр при этом **не заморожен** — дальний край пола (z = −50, 56 м от глаза) сместился на экране ровно на перспективный сдвиг `f·rise/56` (f = 155.9, rise = 0.792 → 95.0, факт 95), полоса 621 px. По ходу уточнена модель: сдвиг края = `f·h/d` при d = 56 (не 100 — дальний край пола, а не «бесконечность»), горизонт в покое `H/2 + f/56`.
- **Направление персонажа — runtime-факт.** `World3D` хранит `facing: Vec3` — последний горизонтальный ввод движения, единичной длины (`length > 0`), дефолт **+Z** (направление клавиши `forward`); `restart_game` восстанавливает дефолт; прыжок на месте и стояние не поворачивают. `pub fn character_facing(&self) -> Vec3`. Бокс симметричен, физику это не меняет — presentation читает, simulation пишет. CPU-тест `character_facing_tracks_the_last_move_and_resets_on_restart` (42/42 runtime): +X, диагональ `(−1,0,−1)/√2` нормирована, jump-in-place сохраняет, restart → +Z. Найдено по ходу: дефолт сначала стоял −Z («спиной к ходу») — исправлен до +Z по факту теста `forward: true` двигает тело в +z.
- **Меш поворачивается по facing** (`scene3d_meshes::turn_to_facing(facing, centre)`): yaw вокруг центра тела от +Z к facing — `atan2(x, z)`; вертикальная компонента facing игнорируется; нулевой/не конечный facing → без поворота. Поворачиваются и точки, и **нормали** (иначе свет «прилипал» бы к старой ориентации). Поворот применяется только к телу персонажа (`world.character_id() == Some(id)`); статичные пропсы не поворачиваются. CPU-тест `turn_to_facing_yaws_about_the_centre`: identity, +X (центр сохраняется, up = up), диагональ 45°, ZERO → identity.
- **GPU: ходьба поворачивает меш** (`walking_turns_the_character_mesh_on_gpu`): анфас (facing +Z) — 325 px, ширина 25; 20 тиков вправо → facing +X, меш повёрнут на 90° и камера видит **ребро** — 0 px (плоскость треугольника точно вдоль луча); назад → `forward` → 325 px, ширина 25 (допуск 2 px / 10 %). Follow-камера держит меш в кадре все три кадра.
- **Standalone.** `--simulate-game3d` печатает `event=game3d_meshes frames=1 vertices=3 light=… facing=Vec3(0.0, 0.0, 1.0)`; CLI-тест `game3d_simulation_resolves_the_schema_6_sample_mesh_binding` проверяет строку (после restart симуляции facing = authored forward +Z).
- **Что не проверено.** Стрейф (вбок) с сохранением ориентации не отделяется от «поворота лицом» — runtime хранит одно направление, раздельного body/head-yaw нет; поворот **мгновенный** (без сглаживания/анимации разворота); персонаж — треугольник-образец, skin/animation заблокированы (`gltf`-крейт не в кэше); окно/present и egui-редактор — desktop занят.
- Проверка (раунд 54): `./tools/build.ps1 -Action verify` PASS — **194 passed + 16 ignored = 210**, 0 failed, fmt/check/clippy PASS. 16 ignored = **15 GPU** (render 4 + player 11, все PASS на DX12 **и** Vulkan, `--test-threads=1`) + 1 helper. Target: **6 847 060 744 bytes (6,38 GiB)**. Lockfile 351.
- **Граница.** Один персонаж, один меш на тело, один свет без тени. Несколько primitives/узлов в одном batch — следующий внутренний срез.

## M7-23 (раунд 54, продолжение): привязка к узлу = всё поддерево; несколько primitives/узлов в одном batch — 2026-11-25

- **Найден дефект: дети узла молча не рисовались.** `mesh_frames` рисовал только primitives собственного меша привязанного узла, а узел без собственного меша (контейнер — обычная glTF-иерархия «тело → детали») **отказывал** `NodeWithoutMesh`, хотя его поддерево полно геометрии. Оба поведения противоречат правилу «не подменять ошибку пустым результатом»: во втором случае ошибка была ложной, в первом — детали пропадали без диагностики. Исправлено: привязка к узлу показывает **узел и всех потомков** (родители раньше детей, порядок документа), `subtree_bounds` вписывает **всё** поддерево в бокс коллайдера (ни один потомок не выступает), отказ по имени — только если узла нет или в поддереве нет вершин. Импортёр гарантирует дерево (цикл → malformed, узел с двумя родителями → Unsupported), обход конечен.
- **Импортёр** (`luxury-assets`, `several_primitives_and_nodes_are_all_kept_in_document_order`, 8/8): mesh с двумя primitives (текстурный + нетекстурный со своим `baseColorFactor`), второй mesh на дочернем узле; всё сохраняется в порядке документа, общие аксессоры не декодируются повторно, изображение — одно.
- **Host (CPU)** (`scene3d_meshes::a_bound_node_shows_its_whole_subtree`, 15/15): встроенный glTF «контейнер → Left/Right × 2 primitives» → **4 batches** (прежний код отклонял этот документ), порядок Left → Right, одна геометрия в пределах узла; пустое поддерево → `NodeWithoutMesh { node: 0 }`. Рендер-крейт не менялся: список мешей рисуется одним depth-пассом по мешу за batch.
- **GPU** (`a_container_node_draws_every_child_on_gpu`, DX12 и Vulkan одинаково): sample `assets/twin.gltf` — контейнер с двумя детьми в 1,5 м; тело, привязанное к контейнеру, рисует **два раздельных силуэта** — колонки `[(147..156), (163..171)]`, ширина 10 px, зазор 6 px (в поддереве 1,75 м → бокс 1 м → scale 0.57; треугольник ≈ 15 px высоты, ≈ 50 px каждый, 100 px всего). Раньше этот документ был отклонён на CPU.
- **Sample → MCP → standalone.** `luxury.project.json` объявляет второй ассет `7c4a2e10-9b51-4f6a-8e2d-3d5b7a9c1e02` (`assets/twin.gltf`, общий `triangle.bin`/`color.png`). `--validate-project` PASS `assets=2`; `--simulate-game3d` без изменений (`frames=1` — Sign привязан к triangle). `assets.list` по stdio отдаёт оба: `triangle` (1 узел) и `twin` (`node_count 3`, `vertex_count 3` — счёт по primitives, а не по вхождениям узлов), без путей; `scene3d.list bodies` читает `asset.node` контейнера как есть. Три теста, пинившие «1 ассет/1 модель» в sample, обновлены по факту.
- **Что не проверено.** Поддерево с несколькими уровнями и поворотом родителя на GPU (CPU покрывает translation-иерархию; мировые трансформы узлов — уже проверенный импортёром parent·child); поддерево с потомком-контейнером внутри контейнера на пикселях; огромные поддеревья (лимиты `MAX_MESH_VERTICES` — на batch, не на поддерево).
- Проверка (раунд 54, продолжение): `./tools/build.ps1 -Action verify` PASS — **196 passed + 17 ignored = 213**, 0 failed, fmt/check/clippy PASS. 17 ignored = **16 GPU** (render 4 + player 12, все PASS на DX12 **и** Vulkan, `--test-threads=1`) + 1 helper. Target: **6 848 064 534 bytes (6,38 GiB)**. Lockfile 351.
- **Граница.** Один бокс коллайдера на тело — поддерево целиком вписано в него (не по-узловая коллизия); поворот персонажа — yaw всего поддерева вокруг центра бокса.

## M7-24 (раунд 55): MCP `set_body3d` перепривязывает меш; узел проверяется против модели; wire-объекты — только объекты — 2026-11-25

- **Перепривязка без delete/create.** `Operation::SetBody3D.asset: Option<Option<AssetBinding>>` — та же семантика, что `camera`/`light`: отсутствует — не менять, `null` — отвязать, объект — привязать. Schema 5, получивший привязку, записывается в 6 (версия не понижается). Wire: `SetBody3d.asset` через `deserialize_nullable`, input-схема `oneOf [binding, null]`, map с разбором `asset_id`. Gateway-тест `set_body3d_rebinds_the_mesh_binding_atomically` (38/38): bind → schema 5→6 rev 1; rebind + name/size в одном batch (absent-keep) → rev 2; отказы (undeclared asset, nil id, **node 7 у существующего ассета**, PNG) не меняют revision и binding; `null` → rev 3, schema остаётся 6; undo возвращает binding байт-в-байт. Wire-тест `set_body3d_rebinds_the_mesh_over_the_wire` (23/23 MCP, реальный sample): unbind → rebind к `twin` контейнеру → name-only edit сохраняет привязку → 4 отказа (`VALIDATION_ERROR`, revision 2) → читается через `scene3d.list bodies`.
- **Узел проверяется против модели — на двух уровнях.** Найден пробел: документ с `node: 7` был валиден (валидатор документа проверяет только `asset_id` и `.gltf`), сохранялся, а standalone отказывал только при рендере. Теперь `StaticModel::node_has_geometry(node)` (поддерево содержит вершины; единый источник истины для gateway, загрузчика и host-а): gateway `check_bindings` после каждой операции → `Validation`; `load_project` → `InvalidData` «scene3d body "Sign" binds node 7 of asset …, which has no geometry to draw» — **сломанный проект не открывается нигде** (редактор, MCP, standalone). CLI-тест `game3d_simulation_refuses_a_binding_to_a_missing_node_by_name` проверяет оба режима (`--validate-project`, `--simulate-game3d`). Host `scene3d_meshes` использует тот же `node_has_geometry` (последняя линия для миров, собранных без gateway).
- **Wire: объектные поля — только объекты.** Найдено по ходу wire-тестом: serde принимает **массив** как struct-последовательность (`["id", 0]` → валидный `WireAssetBinding`), то есть `asset: [id, 0]` молча проходил как привязка — против JSON-схемы контракта (`type: object`). Введён `object_only` (+ `deserialize_nullable`/`deserialize_option_object` через него): binding, light, camera, body — только JSON-объект; массив/скаляр → `VALIDATION_ERROR`. Голый массив раньше мог быть валидной привязкой — теперь нет.
- **Диагностика CLI.** Каждая точка загрузки проекта префиксуется режимом (`--validate-project: …`, `--simulate-game3d: …`, `--runtime-smoke`, `--simulate-project`, `--simulate-game`, `--project`): отказ при открытии всегда говорит, какой режим и почему.
- **Граница stdio.** `--mcp-stdio` остаётся read-only by design (SPEC: write grants выдаёт host, stdio-хост их не имеет; `--mcp-grants` с ним отвергается) — поэтому полный путь перепривязки проверен in-process (`McpHost` + `all_grants`, 23/23), а stdio — чтение (10/10). Сквозной «MCP-мутация → save → reopen» через реальный stdio-процесс **не проверен** и требует host-а с write-grants (окно-редактор, внешний блокер).
- Проверка (раунд 55): `./tools/build.ps1 -Action verify` PASS — **198 passed + 17 ignored = 215**, 0 failed, fmt/check/clippy PASS. 17 ignored = **16 GPU** (render 4 + player 12, все PASS на DX12 **и** Vulkan, `--test-threads=1`; код рендера не менялся, прогон — регрессия). Target: **6 851 366 859 bytes (6,38 GiB)**. Lockfile 351.
- **Граница.** Перепривязка — только `asset_id` + `node`; без per-node scale/offset (fit по поддереву в бокс); одна привязка на тело.

## M7-25 (раунд 55, продолжение): сглаженный разворот меша — `FacingYaw`, presentation-состояние с ограниченной угловой скоростью — 2026-11-25

- **Задача.** `facing` runtime — факт, который меняется в тик нажатия; меш, щёлкающий на 180° в этом тике, читается как глитч. Введено `scene3d_meshes::FacingYaw` — host presentation state: `facing(v)` (новое состояние уже повёрнуто — без swing-in на первом кадре), `advance(facing, dt, rate) -> yaw` (к цели по **кратчайшей дуге**, не более `rate·dt` за шаг, точное прибытие без overshoot/дрожи, непрерывно через шов ±π), `get()`. `rate ≤ 0`, `dt` = 0/NaN или rate NaN → snap. Никогда не сохраняется, на коллизии не влияет; props не поворачиваются.
- **Разделение.** `mesh_frames` (мгновенный snap — прежнее поведение, все прежние тесты без изменений) и `mesh_frames_turned(…, yaw: Option<f32>)` (`None` = snap). Окно-рендера 3D-мешей ещё нет (блокер desktop), поэтому потребители сегодня: `--simulate-game3d` (ведёт yaw по тикам, печатает `yaw=`) и GPU-тест.
- **CPU-тесты** (player lib 17/17): `facing_yaw_turns_along_the_shortest_arc_at_a_bounded_rate` — каждый шаг ≤ rate·dt; четверть оборота +Z→−X идёт коротким путём (100 шагов при π/2 рад/с, 10 мс), не длинным (3π/2); прибытие точно, дальше без движения; полуоборот 200 шагов; цель через шов ±π — коротким путём (100), шаг на шве ≤ rate·dt; snap при rate≤0/dt=0/NaN; вертикальная составляющая facing игнорируется (прыжок не наклоняет меш). `mesh_frames_turned_draws_the_character_at_the_presented_yaw` — плоский к камере треугольник: 45° → ширина ×1/√2 (перспектива, 2‰), 90° → edge-on, yaw == facing воспроизводит snap, `None` == snap. Шаги-счётчики допускают ±1 (float-округление решает, выше или ниже arrival-допуска последний «кусочек»).
- **GPU** (новый, 17-й ignored): `a_presented_yaw_draws_a_half_turned_mesh_on_gpu` — один тик вправо: runtime уже `+X` (snap был бы edge-on ≤ 2 px), через 50 тиков presentation yaw = π/4 → **ширина 18 px = 25·cos 45°** (face-on 25 px), площадь 261 px² (меньше face-on 325, больше сливера); ещё 50 тиков → π/2 → edge-on 0 px, совпадает со snap (±4 px). PASS DX12 и Vulkan.
- **CLI** (`runtime_cli`): `yaw=1.5080` детерминирован — 76 тиков вправо к π/2 и ещё 20 в замороженном после победы мире (facing не меняется, presentation доворачивается) = 96 × 0.01 × π/2; snap показал бы π/2 сразу.
- Проверка: `verify` PASS — **200 passed + 18 ignored = 218**, 0 failed; 18 ignored = **17 GPU** (render 4 + player 13) PASS на DX12 **и** Vulkan + 1 helper. Target **6 852 218 318 bytes (6,38 GiB)**. Lockfile 351.
- **Граница.** Окно-цикл 3D-мешей не подключён (нет 3D-viewport — внешний блокер): в окне yaw ещё не ведётся, только в simulate и GPU-тесте. Разворот — только yaw (наклон/крен по вертикальной скорости не моделируется).

## M7-26 (раунд 55, завершение): повёрнутый родитель доходит до экрана — sample `gltf-turner-project` — 2026-11-25

- **Задача.** Доказать, что rotation родителя в поддереве привязки применяется не только в импортёре, но и на GPU. Импортёр уже поддерживает TRS/matrix (`Quat::from_xyzw`, `T·R·S`); gap был только в проверке.
- **Sample.** Новый изолированный `samples/gltf-turner-project` (не трогает ожидания существующих тестов: `models.len()==2`, `assets_list` и др. остаются на triangle-project): один ассет `turner.gltf` с двумя корнями — node 0 `Plain` (дети ±0.75 по X) и node 3 `Turned` (тот же контейнер с `rotation` [0, √2/2, 0, √2/2]); своя сцена schema 6 (Player/Floor/Sign c биндингом node 0, Goal, камера, свет). `--validate-project` PASS, `--simulate-game3d` PASS (2 кадра, 6 вершин).
- **CPU** (player lib 18/18): `a_rotated_parent_turns_its_subtree` — inline glTF: `world[1]` левый ребёнок → (0, 0, +0.5) (x→−z… (x,y,z)→(z,y,−x)), нормаль +Z → +X; `mesh_frames` — 2 батча на одной экранной колонке (|Δclip-x| < 1e-3), ближний впереди (clip-z), оба side-lit → ambient floor (свет-фара (0,0,−1) ⊥ повёрнутой нормали).
- **GPU** (18-й ignored): `a_rotated_parent_subtree_is_edge_on_on_gpu` — биндинг node 0: два face-on силуэта рядом (25 px, 100 px²); биндинг node 3: **0 px** — оба треугольника edge-on на одной колонке, потому что поворот родителя применился на экране. PASS DX12 и Vulkan.
- Проверка: `verify` PASS — **201 passed + 19 ignored = 220**, 0 failed; 19 ignored = **18 GPU** (render 4 + player 14) PASS на DX12 **и** Vulkan + 1 helper. Target **6 852 502 086 bytes (6,38 GiB)**. Lockfile 351.
- **Граница.** Неравномерный масштаб родителя в subset не допускается glTF-подмножеством (matrix принимается как есть; нормы не пересчитываются через inverse-transpose) — в документированном static subset rotation/uniform-scale достаточны; повороты неинвертированных нормалей при неоднородном масштабе — известное ограничение subset, не нового кода.

## M7-27 (раунд 55, хвост): 3D-путь «авторинг → save → reopen → standalone» через границу файла — 2026-11-25

- **Задача.** M4 «безопасное save/reopen» и M7 «проект → standalone» для 3D-мешей были покрыты по отдельности (gateway-мутации in-memory; standalone на hand-written sample), но не **сквозным** тестом через реальный файл.
- **`gateway_save::a_mesh_rebind_survives_save_and_reopens_for_the_standalone`** (постоянный gateway, owner lock, копия `gltf-triangle-project`): `set_body3d` Sign → twin node 0 → `save` → `persisted_revision 1`, в файле `"schema_version": 6` и id ассета; **свежий** `load_project` видит привязку ровно (twin, node 0), импортирует 2 модели, `node_has_geometry(0)`; затем unbind → save → reopen: документ остаётся schema 6 (версия не понижается), привязок нет. Save suite 8/8.
- **`runtime_cli::standalone_plays_a_rebound_container_mesh`**: документ, который пишет `set_body3d` (Sign → twin), standalone играет до победы и рисует **оба** ребёнка контейнера — `game3d_meshes frames=2 vertices=6`. CLI 9/9.
- **Итог пути.** MCP `set_body3d` (wire 23/23, in-process) → gateway (38/38) → save на диск (8/8) → reopen (load_project) → standalone `--simulate-game3d` (9/9) → GPU-кадры (18 GPU) — каждое звено проверено на реальных данных; единственный непроверенный стык — **stdio-процесс с write-grants** (хост `--mcp-stdio` read-only by design, write-grants выдаёт оконный редактор — внешний блокер).
- Проверка: `verify` PASS — **203 passed + 19 ignored = 222**, 0 failed, fmt/check/clippy PASS. Код рендера/runtime в этом срезе не менялся — 18 GPU PASS DX12+Vulkan зафиксированы в M7-26 на том же коде. Target **6 852 960 312 bytes (6,38 GiB)**. Lockfile 351.
- **Осталось (все с внешними блокерами)**: 3D-viewport в окне и `FacingYaw` в оконном цикле (desktop занят — запрет user на window/focus-инструменты); egui-редактор hierarchy/inspector (`egui-wgpu 0.31` ↔ `wgpu 29`); glTF skin/animation (`gltf`/`parry` нет в offline-cache); PBR/directional shadow; Linux-хост; реальное аудио-устройство; CI/security/пользовательские проверки. Внутренние срезы без блокеров в M7 исчерпаны.

## M7-28 (раунд 56): импорт glTF skin — bind pose, joints, weights, лимиты — 2026-11-25

- **Сверка с ROADMAP.** П. 5 M7 «импортировать один skeleton/skin glTF; отдельно проверить bind pose, joint indices, weights и лимиты данных» считался заблокированным отсутствием `gltf`-крейта в кэше — **ошибка карты блокеров**: импортёр собственный (serde_json), зависимость не нужна. Skins импортируются; clips (п. 6) по-прежнему `GLTF_UNSUPPORTED animations`.
- **Импортёр** ([gltf.rs](../../crates/luxury-assets/src/gltf/mod.rs)): `skins[]` → `StaticModel.skins: Vec<Skin>` (`name`, `joints` — node-индексы, `inverse_bind: Vec<Mat4>` из accessor MAT4 FLOAT; absent → identity по спецификации); `node_skins[node]`; `parents[node]`. Атрибуты `JOINTS_0` (UBYTE/USHORT VEC4) + `WEIGHTS_0` (FLOAT VEC4) → `Primitive.skin: Option<SkinWeights>`. Лимиты: `MAX_JOINTS = 64`, `MAX_SKINS = 16` (TooLarge/Unsupported по имени). Диагностика (Malformed): пустые joints, joint не node, `nodes[].skin` вне диапазона / без mesh, число IBM ≠ joints, NaN в IBM, JOINTS/WEIGHTS по одиночке, count ≠ vertices, отрицательный вес, сумма весов ≠ 1 (±1e-3), joint-индекс ≥ palette, skin-данные на rigid mesh и наоборот. `skeleton` игнорируется.
- **Правило размещения** (`StaticModel::node_to_model(node)`): glTF игнорирует TRS узла со skin — в bind pose `Σ wᵢ·world(jointᵢ)·IBMᵢ ≡ I`, вершины уже в пространстве **родителя**; rigid-узел применяет свой `world`. Единый источник для `node_bounds`, `fit_transform` и вершин/нормалей кадра ([scene3d_meshes.rs](../../crates/luxury-runtime/src/scene3d_meshes/mod.rs)); `skin_matrix(skin, joint, global)` — для будущего clip sampling.
- **Тесты.** assets 9/9 (+`a_skin_is_imported_with_its_bind_pose_and_limits`: IBM = inverse translation (0,2,0) → (0,−2,0), identity при absent, 6 malformed-кейсов, >64 joints → Unsupported; устаревшие «skins rejected» кейсы перенесены в malformed с точными именами). scene 38/38 (fixture «вне subset» — теперь `animations`). player lib 19/19 (+`a_skinned_node_is_placed_by_its_parent_not_its_own_transform`: skinned-кадр ≡ rigid-контроль clip ±1e-5; негативный контроль — rigid с quarter-turn edge-on (ширина < 1/10), skinned с тем же turn — face-on; важно: fit центрирует по AABB, поэтому перенос узла на clip не влияет — контроль должен быть по форме, не позиции). **GPU** `a_skinned_mesh_draws_its_bind_pose_on_gpu` (DX12 + Vulkan): skinned triangle face-on > 60 px, width > 15; кадры с собственным quarter-turn и без — **попиксельно равны**.
- Проверка: `verify` PASS — **205 passed + 20 ignored = 225**, 0 failed; **19 GPU** (render 4 + player 15) PASS DX12 + Vulkan; fmt/check/clippy PASS. Target **6 860 931 043 bytes (6,39 GiB)**. Lockfile 351.
- **Не проверено / осталось:** clip sampling и pose-анимация (ROADMAP п. 6 — следующая задача, без новых зависимостей: channels/samplers уже в `animations[]`), idle/walk blend, PBR/directional shadow, Rapier (п. 7), а также прежние внешние блокеры (окно, egui, Linux, audio, stdio write-path). Skin с >64 joints, скин с несколькими узлами-потребителями, анимация не импортируются — диагностируются по имени.

## M7-29 (раунд 56): импорт glTF clip, sampling и pose до пикселей — 2026-11-25

- **Сверка с ROADMAP.** П. 6 M7 «sampling/skinning одного clip и тест известных pose» — без новых зависимостей (как и skin в M7-28, «блокер `gltf`-крейта» был ошибкой карты).
- **Импортёр** ([gltf.rs](../../crates/luxury-assets/src/gltf/mod.rs)): `animations[]` → `StaticModel.animations: Vec<Animation>` (`name`, `channels`), `Channel { node, path: TrsPath, times, values }` (translation/scale VEC3, rotation VEC4 → нормализованный `Quat`). Лимиты: `MAX_ANIMATIONS = 16`, `MAX_KEYS = 100 000`. Диагностика по имени: sampler/node вне диапазона, `path weights` (morph) → Unsupported, интерполяция ≠ LINEAR (STEP/CUBICSPLINE) → Unsupported, < 2 ключей, времена не возрастают от нуля, NaN, rotation не unit-length, output count ≠ input, один узел+свойство дважды в клипе.
- **Sampling.** `Channel::sample(t)` — LINEAR lerp для translation/scale, **shortest-arc** для rotation (flip в полушарию ближнего ключа, nlerp, renormalise), clamp к первому/последнему ключу. `Animation::sample(t, node_count) -> Vec<Option<NodeTrs>>` — каналы одного узла **объединяются по свойствам** (дефект найден тестом: второй канал узла перезаписывал весь TRS); looping — ответственность caller'а (`t % duration`). `StaticModel::posed_worlds(&pose)` — локальные матрицы с override → resolve через parents; `posed_worlds(&[]) == world`.
- **Тест известных pose** (assets `a_clip_is_imported_sampled_and_applied_as_a_pose`): translation (0→2) на Arm, rotation identity → quarter turn, scale 1→3 на Tip; t=0 ≡ rest; t=0.5: x=1, **45°** ((1,0,0)→(√2/2,0,−√2/2)); t=2: x=2, +X→−Z, Tip ×3 повёрнут вместе с Arm; clamp (−1→первый, 5→последний); `2 % duration` → первый; 3 malformed-кейса. assets 10/10.
- **Host до пикселей.** `MeshPose { asset, worlds }` + `mesh_frames_posed(…, yaw, &pose)`; `vertex_matrix(model, node, worlds, primitive, vertex)` — **единый путь**: skinned вершина = `Σ wᵢ · (worlds[jointᵢ] · IBMᵢ) · v` (rest → bind pose ≡ parent world), rigid → `worlds[node]`; fit всегда по **rest** bounds (бокс не «дышит» с анимацией); `MeshBindError::PoseLength` по имени. CPU `a_sampled_clip_poses_the_skinned_mesh`: t=0 vertex-for-vertex ≡ unposed, t=1 edge-on (< 1/10 ширины), t=0.5 между. **GPU** `a_sampled_clip_poses_the_skinned_mesh_on_gpu` (DX12 + Vulkan): rest **325 px w=25** = t0 (**попиксельно**), t=0.5 **232 px w=18** (= 25·cos45°), t=1 **24 px w=2**.
- Проверка: `verify` PASS — **207 passed + 21 ignored = 228**, 0 failed; **20 GPU** (render 4 + player 16) PASS DX12 + Vulkan; fmt/check/clippy PASS. Target **6 870 193 652 bytes (6,40 GiB)**. Lockfile 351. Замеченный **flaky**: `owner_lock::owner_contention_aliases…` упал один раз в параллельном workspace-прогоне (изолированно и повторно PASS) — тайминг contention-теста с процессами, не связан с изменением; не «PASS по умолчанию» — отмечен.
- **Не проверено / осталось:** idle/walk **blend** (ROADMAP п. 6 вторая половина: два клипа + cross-fade по скорости движения), clip в standalone-цикле (`--simulate-game3d` время → pose; сейчас pose передаётся явным аргументом), root motion (по ROADmap — не требуется), PBR/shadow, Rapier (п. 7), окно/egui/Linux/audio/stdio-write. `STEP`/`CUBICSPLINE` не импортируются — диагностируются.

## M7-30 (раунд 57): idle/walk blend и clip в standalone-цикле — 2026-11-25

- **Сверка с ROADMAP.** П. 6, вторая половина: «простой idle/walk blend (idle может быть bind pose, walk — clip), без root-motion graph» — закрыт. П. 7, часть «связать скорость движения с idle/walk» — закрыта (Rapier-часть п. 7 — отдельный блокер, см. карту). Без новых зависимостей.
- **Blend на уровне ассета** ([gltf.rs](../../crates/luxury-assets/src/gltf/mod.rs)): `NodeTrs::blend(other, w)` — translation/scale lerp, rotation **slerp по кратчайшей дуге** (nlerp давал 0.45° ошибки на 67.5° — заменён; в `Channel::sample` тоже slerp), концы **точно** равны входам (без renormalize-дрейфа); `blend_poses(from, to, w)` — по узлам, узел, который драйвит только одна pose, blends с rest; clamp веса, NaN → 0. Тест `poses_blend_node_by_node_along_the_shortest_arc` (концы, половина = ровно полдуги, flip знака кватерниона, clamp, NaN, разная длина). assets **11/11**.
- **`Locomotion`** (host, [scene3d_meshes.rs](../../crates/luxury-runtime/src/scene3d_meshes/mod.rs)): `walk_weight` движется линейно к 1/0 со скоростью `1/fade_seconds` (по умолчанию 0.2 с), `advance(moving, dt)` — clamp на концах, dt ≤ 0/NaN — без изменений, fade ≤ 0 → snap; `is_walking()` (> 0.5); `pose(model, asset, idle: Option<&Animation>, walk, time)` — idle-клип или bind pose, cross-fade через `blend_poses` → `posed_worlds` → `MeshPose`; looping — `time % duration` (поэтому `t == duration` — первый ключ, отражено в тесте). Host presentation state, как `FacingYaw`: не сохраняется, на коллизии не влияет. CPU `locomotion_blends_idle_and_walk_without_a_pop`: вес 0 → 0.5 → 1 → 0.75 → 0.5 → 0 монотонно, pose w=0 ≡ `model.world`, w=1 ≡ clip, полдуги точно (1e-5), ширина кадра между.
- **GPU** `locomotion_blends_idle_and_walk_on_gpu` (DX12 + Vulkan, RTX 3060): idle ≡ bind pose **попиксельно**; тики 5/10/15/20 → ширина **23 → 21 → 16 → 10 px** монотонно (rest 25); walking = 25·cos 67.5° ≈ 10 ✓, half = 25·cos 33.75° ≈ 21 ✓; назад к idle ≡ rest попиксельно.
- **Standalone** (`--simulate-game3d`, [main.rs](../../apps/player/src/main.rs)): `Locomotion::idle(0.2)` движется по input каждого тика (`advance(true)` пока идёт, `advance(false)` в замороженном после победы мире), отчёт `event=game3d_locomotion state=… walk=… walk_peak=… clip=<name|none> clip_time=… clip_vertices=…`; clip — `animations[0]` ассета персонажа, семплируется на `step·won_tick`, решается в вершины через `mesh_frames_posed` (сломанный clip роняет прогон по имени). Новый sample **`samples/gltf-walk-project`** (manifest schema 1, scene schema 6: `Player` → `walk.gltf` node 1 — skinned triangle + clip `Walk`, `Sign` → triangle): `walk.bin` (268 B) генерируется `tools/make-walk-bin.ps1` (файл закоммичен; скрипт — источник раскладки). CLI `standalone_walks_the_character_clip_and_idles_after_the_win`: `walk_peak=1.00 clip=Walk clip_time=0.760 clip_vertices=6`, `frames=2 vertices=6`; проект без clip → `clip=none clip_vertices=0`, всё равно `walk_peak=1.00`. CLI **10/10**.
- Проверка: `verify` PASS — **210 passed + 22 ignored = 232**, 0 failed; **21 GPU** (render 4 + player 17) PASS DX12 + Vulkan; fmt/check/clippy PASS. Target **6 872 150 551 bytes (6,40 GiB)**. Lockfile 351. `owner_lock` flaky не повторился.
- **Не проверено / осталось:** окно/present (desktop занят) — в реальном окне `Locomotion` должен advance-иться в render-цикле по скорости тела, а не input'у; Rapier 3D (п. 7, нет в кэше — блокер); PBR/directional shadow (п. 3–4); STEP/CUBICSPLINE; root motion (по ROADMAP не требуется); Linux/audio/stdio-write/CI/security.
- **Следующий срез:** ROADMAP п. 3–4 — PBR material (metallic/roughness из pbrMetallicRoughness, уже читается ase_color_factor) и одна directional shadow (shadow map pass → depth compare в mesh-pass) на GPU без окна; окно — при свободном desktop.

Приоритет: transport-гейты и persistence M4 закрыты в границах прототипа, edit/play separation (M4-10), **M6 решён ADR-019**, **M4-11/ADR-020: egui 0.31.1 как редакторский UI (headless)**, **M4-12: UI save/reopen через owner lock**, **M1-06: GPU smoke без окна**, **M3-11/M3-12: 2D-игра доходит до GPU-пикселей с HUD/pause/mute/restart**, **M5-03: text_scale дефект найден GPU-тестом и исправлен**, **M5-04: runtime menus/settings, gamepad focus, reduced_motion**, **M7-09/M7-10: 3D-кадр на GPU с depth buffer**, M7-11…M7-17 (триггеры, follow-камера, HUD поверх depth, wall-probe, frame pacing), **M7-18: glTF static subset — импортёр + проект + MCP `assets.list`**, **M7-19: GPU mesh-pass — glTF-меш на пикселях (DX12+Vulkan)**, **M7-20: ассет в playable — body→asset (schema 6), общий depth-пасс меш+бокс, MCP-схема**, **M7-21: свет — поле сцены, динамическое тело несёт меш (GPU-прыжок 33 px = расчёт 32.5), sample schema 6 → standalone (`--simulate-game3d` резолвит биндинг)**, **M7-22: follow-камера несёт меш через прыжок (bbox пиксельно-тот-же), ходьба поворачивает меш по `character_facing` (анфас 325 px → ребро 0 px → анфас), MCP: `camera: null` реально убирает камеру, `scene3d.list bodies` читает `asset`**, **M7-23: привязка к узлу = всё поддерево (дефект «дети узла молча не рисовались» закрыт; контейнер с двумя детьми — два силуэта на GPU), sample `twin.gltf` читается по MCP**, **M7-24: MCP `set_body3d` перепривязывает меш (bind/unbind/absent-keep, schema 5→6, undo), узел проверяется против модели в gateway и при открытии проекта, wire-объекты принимают только объекты (массив как struct-sequence закрыт)**, **M7-25: сглаженный разворот меша — `FacingYaw` (кратчайшая дуга, ограниченная угловая скорость, шов ±π), GPU: 45° → 18 px = 25·cos 45°, snap → edge-on)**, **повёрнутый родитель доходит до экрана (sample `gltf-turner-project`: plain 25 px → turned 0 px, CPU: world-матрицы, колонка, глубина, side-lit)**, **сквозной 3D-путь через файл: rebind → save (schema 6) → reopen → standalone frames=2 vertices=6 (M7-27)**, **M7-28: импорт glTF skin — bind pose/joints/weights/лимиты (64 joints, 16 skins), правило размещения skinned-узла через родителя (TRS узла игнорируется), CPU + GPU (попиксельно тот же кадр при собственном повороте)**, **M7-29: glTF clip — импорт LINEAR-каналов, sampling (nlerp shortest-arc, clamp, объединение каналов узла), `posed_worlds`, `mesh_frames_posed` до пикселей (rest 325 px = t0, 45° 232 px, edge-on 24 px)**, **M7-30: idle/walk blend (`blend_poses` slerp, `Locomotion` 0.2 с fade, GPU 23→21→16→10 px монотонно) + clip в standalone (`walk_peak`, `samples/gltf-walk-project`, CLI 10/10)**. Путь «проект → редактор/MCP → сохранение → standalone» замкнут для 2D и 3D на уровне gateway + in-process MCP + CPU-harness; GPU-рендер 2D-игры, 3D с depth и импортированного glTF-меша проверен **без окна** на реальном устройстве. Known issue: flaky `0xC0000005` Vulkan при параллельных GPU-тестах в одном процессе (митигация `--test-threads=1`). Внешние блокеры: окно/present и egui-окно редактора (desktop занят; `egui-wgpu` на `wgpu 29`), glTF skin/animation (крейт `gltf`/`parry` не в кэше; static subset реализован своим импортёром), PBR/directional shadow, Linux-хост, реальное audio-устройство. Внутренние срезы без блокеров: 3D-viewport в окне (когда desktop освободится; в окне подключить `FacingYaw`).



Known issues, не блокирующие прототип: файловый лимит сцены 1 МиБ ограничивает документ ≈2280 сущностей при схемном лимите 4096 (pretty-JSON ~459 байт на сущность) — перед ростом сцен нужен компактный формат или осознанное повышение лимита; duplicate-key raw-byte (см. M4-04); GUI `reparent` collider player проходит документ, но runtime отклоняет (pre-existing).



M2-06 read-only MCP stdio host завершён в локальных границах Windows/CPU: handshake/version/capabilities, три чтения, owner lock, bounded cursor/response и process smoke проверены. M2-07 завершил измеренный ECS choice (hecs 0.11.2, ADR-017). M3-01 создал `luxury-runtime` 0.1: stable UUID projection, hierarchy, iterative world-transform propagation, bounded transactional mutation, painter-order sprite extraction и CPU-only process smoke; static `--project` presentation уже потребляет runtime quads. M3-02 добавил `RuntimeWorld::step` с явным integrate→validate→commit→tick порядком, velocity component и `RuntimeRunner` на `FixedClock`; проверено unit-тестами, native player тики ещё не исполняет. M3-03 добавил `MoveInput`/`Controller` (same-tick движение контролируемой сущности), active `Camera2D`/`CameraView2D` и renderer camera uniform (center/span); проверено CPU unit/naga, но GPU path и player loop не запускались. M3-04 добавил optional scene schema 2 gameplay (player/move_speed/camera) с закрытой validation и migration note, применяет `Controller`/`Camera2D`/active camera при построении runtime, использует authored camera в стартовом кадре и исполняет CPU-only `--simulate-project` (120×10 ms, проверка displacement/camera follow); проверено unit/process tests, окно/GPU не запускались. M3-05 подключил `RuntimeRunner` к native `--project` loop: физические WASD/стрелки → `MoveInput`, bounded fixed ticks, per-frame camera uniform и vertex-stream update без перезагрузки текстур; player unit test и CPU session test проходят, окно/GPU не запускались. M3-06 добавил scene schema 3 optional AABB collider, `ColliderComponent`, hierarchy-aware world bounds, `collider_bounds`/`colliding_pairs` и axis-separated stop/slide/no-tunnel разрешение authored root player против статических colliders; unit/process tests и полный verify PASS, окно/GPU не запускались. M3-07 добавил scene schema 4 goal/hazard triggers, `GameStatus`/`goals_*`/`trigger*`/`restart_game`, hazard precedence, terminal freeze, `--simulate-game` и `samples/collect-project`; unit/process tests и полный verify (**81 passed + 2 ignored**) PASS, окно/GPU не запускались. M3-08 добавил `GameHud`/`PlayHud` snapshot, `elapsed` из tick, pause/restart controls, session stop clock без catch-up и диагностические `event=game_*`; unit tests и полный verify (**83 passed + 2 ignored**) PASS, окно/GPU не запускались. M3-09 добавил [AudioEngine](../../apps/player/src/audio.rs) на `kira =0.12.6` (`cpal`, без audio-кодеков): generated 48 kHz mono cues (`Goal`/`Won`/`Lost`), нефатальный отказ устройства (`event=audio_unavailable`), mute (`M`) и `MockBackend`-тесты; полный verify (**85 passed + 2 ignored**) PASS, окно/GPU и реальный audio output не запускались. Следующий CPU-only срез — **M3-10**: rendered HUD/pause/status overlay или camera follow-offset (CPU-проверяемые), затем packaged 15-минутный playable smoke. GPU acceptance, реальный audio output и реальный window path — только когда desktop свободен. Параллельно остаются: runtime asset catalog как реальная модель для будущего `assets.list`, request-size/depth и duplicate-key enforcement, если SDK их не даёт. Не фабриковать `assets.list`/`diagnostics.start`/`jobs.*` без backing. Mutations/grants/undo/save остаются M4 после §4 gate (verified identity, staging/write path, session semantics) и не должны появляться как read-tool расширение. GPU M2-02 pixel acceptance, Linux M1 gate и clean-machine остаются открытыми; computer use/окна/GPU tests не запускать, пока пользователь играет. Владелец — lead, долгосрочный goal M1–M7 активен; не ждать нового «продолжай» после каждого среза.



Предварительный GPU test plan, не заявленная поддержка: Windows x64 DX12 + Vulkan на доступном hardware; Linux x64 Vulkan на одной записанной distro/display configuration. Точные GPU/driver/OS minima утвердить по M1 measurements, не по предполагаемым характеристикам машины.



## M1-07: headless-проверка распакованного Windows ZIP — 2026-11-25

- [Проверка пакета](../../tools/test-package.ps1) принимает `-Headless`: проверяет закрытый manifest/байты/хеши, копирует пакет в Unicode/spaces TEMP вне checkout и запускает `--help` с несвязанным CWD и system PATH. Обычный режим оставлен для GPU smoke и трёх негативных asset cases.
- В PowerShell на Windows распакован исторический dev ZIP от 2026-11-16; SHA-256 EXE совпал с ранее зафиксированным `e4a16ead5c64260d264d61a5699199a731f0aebbe12ee9d63bfb65c16d853a9c`. `test-package.ps1 -Headless`: PASS, exit 0 для `--help`, `PassedCases=1`, retained copy/logs 27 738 479 bytes. Новая сборка/Cargo, native present/GPU, asset negatives и Linux не запускались. Это проверка инструмента на историческом пакете, не готовность текущего релиза.
- Следующий срез: Linux `tar.gz` с executable bit и архивный round-trip в Windows/Linux CI. Очередь и условия передачи — [план исполнения](EXECUTION_PLAN.md).

## M1-08: кроссплатформенные архивы и CI round-trip — 2026-11-25

- [Упаковщик](../../tools/package-player.ps1) готовит Windows ZIP или Linux `tar.gz` с executable bit и платформенным manifest. [Верификатор](../../tools/test-package.ps1) проверяет Linux-права до и после переноса; штатный Windows GPU-путь оставлен. [CI](../../.github/workflows/ci.yml) собирает архив, распаковывает его, запускает headless-проверку, сверяет хеш lockfile и на Linux проверяет shared libs. Конфигурация CI не равна выполненному прогону.
- На Windows/PowerShell 5.1 проверены синтаксис скриптов и PowerShell блока CI, повторный round-trip исторического ZIP (`--help` exit 0, `PassedCases=1`, 27 738 479 bytes retained), отказ запуска при несовпадении хеша (изменён байт ассета того же размера) и отказ упаковщика перезаписать существующий пакет до сборки. Проверки Linux и native present/audio не запускались. Валидатор полного YAML локально недоступен.
- Wrapper `verify` с установленными бинарниками pin toolchain: fmt PASS; workspace check остановился на отсутствующем в офлайн registry index `wgpu`, Clippy/tests/headless run не выполнены. `target` до/после: 6 873 960 502 → 6 873 960 501 bytes, без очистки или загрузки зависимостей. Для свежей сборки нужен подготовленный locked dependency cache или выделенный CI runner; исторический ZIP не подменяет эту проверку.

## B1/B2: проверка сохранения в play и точный MCP admission — 2026-11-25

- B1: production guard уже существовал в `CommandGateway::begin`; добавлен [filesystem regression](../../crates/luxury-scene/tests/gateway_save.rs) для `PLAY_ACTIVE` у GUI/MCP, authorized receipt replay при play и stale revision, отказа после отзыва grant и успешного использования непринятого ключа после `end_play`. Fault injection/durability остаются отдельной задачей.
- B2: [reader](../../crates/luxury-mcp/src/admission.rs) считает 262144 wire bytes вместе с LF/CRLF и сравнивает ключи после JSON-unescape внутри одного объекта; новый набор unit/process cases включает escaped duplicate, wide object, exact frame cap, отказ без ожидания LF и освобождение owner. SDK и публичный read-only каталог не расширены.
- Запущена одна подготовка существующих закреплённых Windows dependencies: `cargo fetch --locked --target x86_64-pc-windows-msvc`, без смены TLS/registry, без retry. Не удалось получить `crates.io config.json` (0 bytes за 25 s); SHA-256 `Cargo.lock` не изменился. После интеграции `build.ps1 -Action fmt` и `check-docs.ps1` PASS (15 Markdown, 342 file links, 7 JSON blocks); `target` 6 873 960 501 bytes до/после. Runtime-тесты B1/B2 пока не подтверждены; требуется кеш locked dependencies или выделенный runner. План [пакетной проверки Collect](EXECUTION_PLAN.md) дополнен точным headless и desktop-сценариями.

## M3: Collect в dev-архиве и headless-проверка — 2026-11-25

- [Упаковщик](../../tools/package-player.ps1) получил опциональный `-IncludeCollect` для трёх файлов образца; [верификатор](../../tools/test-package.ps1) допускает только весь набор или его отсутствие, а `-Headless -RequireCollect` дополнительно запускает `--simulate-game` с абсолютным путём к перенесённому проекту и перепроверяет хеши после запуска.
- Windows/PowerShell 5.1: проверен реальный распакованный тестовый ZIP, собранный вручную из существовавшего debug EXE (SHA-256 `d6f33c47f40da75da942ef5bfc2efe41c0141f1246fcf914dc230facab5aa991`) и файлов образца. Не release и не результат новой сборки. PASS: `--help` и Collect exit 0 (`PassedCases=2`, победа за 101 тик, goals 2/2, после restart 0/2 и tick 0); хеши сохранены, retained copy/logs 21 505 200 bytes. Изменённый байт PNG и частичный manifest отклонены до запуска. Исторический базовый пакет по-прежнему PASS (`PassedCases=1`), а с `-RequireCollect` — отказ.
- Синтаксис скриптов проверен; `target` 6 873 960 501 bytes. Не запускались свежая release-сборка, Linux, GPU, звук и настоящее прохождение. CI остаётся на базовом архиве до первого подтверждённого A2 round-trip; нативный сценарий — в [плане исполнения](EXECUTION_PLAN.md).

## B1: ограничение автоматического отката и recovery — 2026-11-25

- [SceneSaver](../../crates/luxury-scene/src/capability.rs) пробует восстановить live из `.bak` только если эта попытка save уже перенесла live в backup, ещё не установила staging и повторная проверка подтверждает `NotFound`. Чужая ошибка доступа к live не считается его отсутствием. Явный recovery отвергает backup с несколькими hardlink; [регрессия](../../crates/luxury-scene/tests/gateway_save.rs) фиксирует отсутствие live и неизменность обоих имён backup/alias.
- Это не подтверждение crash safety: fault injection в промежутке двух rename, классификация ошибки flush после установки, коллизии имени `.bak` и отсутствие атомарного CAS с внешним writer остаются отдельными задачами. Форматирование PASS; адресный `build.ps1 -Action test -Package luxury-scene` остановился до компиляции: в офлайн-индексе отсутствует `wgpu` (резолвится весь workspace). Отдельный запрос публичного `index.crates.io/config.json` также завершился timeout, получено 0 bytes. `target` до/после: 6 873 960 501 bytes. Тесты этого изменения не запускались.

## B1: live-файл установлен, но flush не подтверждён — 2026-11-25

- [SceneSaver](../../crates/luxury-scene/src/capability.rs) различает отказ до установки и установленный live-файл с неуспешным flush каталога. Во втором случае [gateway](../../crates/luxury-scene/src/gateway/mod.rs) обновляет baseline/revision по установленному документу и сохраняет терминальный исход `SAVE_DURABILITY_UNCONFIRMED`; тот же request key не запускает запись или ротацию backup. [MCP v0](../mcp/SPEC.md) описывает исход как non-retryable для in-process адаптера; публичных write tools нет.
- Добавлена Windows unit-регрессия с инъекцией после установки staging: проверяет live/backup bytes, revision/dirty, повтор ключа без ротации, конфликт изменённых аргументов и последующую запись с новым ключом. Это не power-loss test и не доказательство атомарности двух rename. Форматирование и docs PASS; тест не запускался из-за ранее подтверждённого отсутствия registry cache (`wgpu`) и недоступности crates.io. `target` до/после 6 873 960 501 bytes. Срез остаётся implemented/unverified.

## B1: инъекция отказа между переименованиями — 2026-11-25

- В [saver](../../crates/luxury-scene/src/capability.rs) добавлена одноразовая точка отказа только при `cfg(test)` после переноса live в `.bak`, но до установки staging. [Windows unit-тест](../../crates/luxury-scene/src/gateway/mod.rs) проверяет `Io`, возврат оригинальных live-байтов, отсутствие staging/лишнего backup, неизменный persisted revision, сохранённые в памяти правки и нормальный save с тем же ключом. Тест flush после установки использует тот же fixture; production-путь fault injection не содержит. [MCP-спецификация](../mcp/SPEC.md) уточнена: два rename не являются единой атомарной заменой или проверкой сбоя питания.
- `build.ps1 -Action fmt` PASS; `build.ps1 -Action test -Package luxury-scene` снова остановился при offline resolution `wgpu` до компиляции. `target` до/после 6 873 960 501 bytes. Оба теста требуют подтверждения на Windows/NTFS с подготовленным кешем. Отказ самого rollback и конфликт имени backup остаются открыты.

## B1: отказ при коллизии пути резервной копии — 2026-11-25

- [Owner-backed loader](../../crates/luxury-scene/src/capability.rs) отказывает, если объявленный в манифесте путь ассета совпадает с `<startup_scene>.bak` с учётом консервативного сравнения регистра. Перед ротацией saver отклоняет существующий backup, если он не обычный файл, несёт reparse attribute или имеет несколько hardlink; ошибку удаления больше не игнорирует. [Windows-тесты](../../crates/luxury-scene/tests/gateway_save.rs) фиксируют сохранность исходного документа, declared asset и linked backup. Лексическая проверка не покрывает все алиасы файловой системы и косвенные URI glTF; полной проверки происхождения существующего `.bak` пока нет.
- `build.ps1 -Action fmt` PASS, `check-docs.ps1` PASS, `target` без роста (6 873 960 501 bytes). Runtime-тесты not run: ранее подтверждённый blocker офлайн registry не изменён; повторный fetch не запускался. Сначала прогнать `build.ps1 -Action test -Package luxury-scene` на подготовленном NTFS runner, затем workspace `verify` и отдельно подтвердить release-архивы на обеих ОС.

## M1: native smoke из распакованного пакета с явным backend — 2026-11-25

- [Верификатор архива](../../tools/test-package.ps1) запускает bounded `--smoke --backend` из перенесённой копии. Linux native smoke требует явный `-Backend vulkan`; Windows поддерживает DX12/Vulkan/auto. PASS требует корректный отчёт о backend (при явном выборе), не менее 8 кадров, resize 800×450, zero-size guard и три прежних отрицательных asset cases. CI `-Headless` не изменён и запрещает `-Backend`.
- Windows PowerShell 5.1 parser PASS; конфликт `-Headless -Backend vulkan` отклоняется до запуска; исторический Windows пакет по-прежнему `PassedCases=1` (`--help` exit 0, 27 738 479 bytes retained). Документация PASS. Не запускались окно/GPU, Linux или свежая сборка; только готовность маршрута приёмки, не её прохождение. Подготовлен отдельный check на task board.

## M1: отрицательные проверки распакованного архива в CI — 2026-11-25

- [CI](../../.github/workflows/ci.yml) после положительного round-trip проверяет отказ при подмене байта ассета без изменения размера. Linux дополнительно проверяет потерю executable bit. Мутации выполняются только в свежей распакованной копии на runner, исходный архив не затрагивается, GPU не запускается.
- На Windows PowerShell 5.1 выполнен именно новый PowerShell-блок CI на историческом ZIP: ожидаемый `Hash mismatch`, исходный SHA-256 восстановлен, повторный `--help` exit 0 (`PassedCases=1`). Полный workflow, Linux и свежая сборка не запускались. Target не перестраивался.

## M1: единая команда для прогона архива локально и в CI — 2026-11-25

- [test-archive.ps1](../../tools/test-archive.ps1) вынес проверку фактического архива из workflow в команду для подготовленного стенда: извлечение доверенного ZIP/tar.gz, проверка layout, явный lock SHA-256 (до запуска player), headless-проверка и отрицательные проверки SHA-256/Unix executable bit. [CI](../../.github/workflows/ci.yml) вызывает тот же скрипт.
- Windows PowerShell 5.1: исторический ZIP прошёл round-trip (`PassedCases=1`) и тест подмены ассета; неверный lock hash отклонён до запуска, SHA-256 исходного ZIP не изменился (`4c8c85a1d36dcb61c9c63e9adc62a45512b9bf8b3e07e9b4ece046b98aea16ec`). Локальный PowerShell parser PASS. Новой сборки, полного CI, Linux, окна и GPU не было.

## M3: Collect round-trip как ручной CI-сценарий — 2026-11-25

- [Workflow](../../.github/workflows/ci.yml) оставляет базовый архив на push/PR; ручной `workflow_dispatch` с `collect=true` включает `-IncludeCollect` при упаковке и `-RequireCollect` при проверке обеих платформ. Публикация не добавлена.
- На Windows PowerShell 5.1 общий [test-archive.ps1](../../tools/test-archive.ps1) прошёл на прежнем тестовом Collect ZIP с debug EXE: `PassedCases=2`, `--help` и game simulation exit 0, подмена байта отклонена. SHA-256 ZIP `694a62e94c6e76ae4ce855fe8cb7c22726c4e21ce4c5f6e60ac7749f16f87814` неизменен. Совпадение поля lock hash тестового манифеста не делает debug EXE свежим release. PowerShell-блок CI разобран локальным parser; CI dispatch, Linux и окно не запускались.

## M1/M3: Windows packager из отдельного рабочего каталога — 2026-11-25

- [Упаковщик](../../tools/package-player.ps1) разрешает относительный `-OutputDirectory` от текущей PowerShell location, а не от process CWD, и явно отклоняет другие providers. В отдельной временной фикстуре исполнен актуальный упаковщик с `-IncludeCollect` и относительным путём с пробелами. Копия `build.ps1` в фикстуре только проверяла аргументы `build -Package luxury-player -Profile release`; в качестве её результата использован ранее проверенный debug EXE, никакого Cargo и свежей release-сборки не было.
- Windows/PowerShell 5.1: полученный ZIP прошёл [полный headless round-trip](../../tools/test-archive.ps1) (`PassedCases=2`, отказ при подмене байта), размер 6 611 188 bytes, SHA-256 `c1a7b848ce58361a50c5f81bef1020abe9829917a86fb9553d550aa43761646c`. `Env:PATH` как путь назначения отклонён. Linux/GPU/audio и свежие артефакты остаются неподтверждёнными.

## M3: отказ при неполной распаковке Collect — 2026-11-25

- [Архивная проверка](../../tools/test-archive.ps1) с `-RequireCollect` теперь временно убирает PNG из собственной распакованной копии, требует точного отказа `Missing package file` и возвращает файл. Проверены на Windows PowerShell 5.1: оба положительных запуска, прежний отказ при подмене байта, новый отказ при пропаже PNG, неизменные SHA-256 исходного ZIP и возвращённой текстуры. Синтаксис и docs PASS. Использован тот же тестовый ZIP с debug EXE, без Cargo/GPU/Linux; это проверка комплектации до запуска, не декодирование PNG.

## Пакетный smoke: отказ на неполной Collect — 2026-11-25

- Актуальный [test-archive](../../tools/test-archive.ps1) прогнан повторно на тестовом Collect ZIP и базовом историческом ZIP: положительные `PassedCases=2`/`1`, отказ при подмене ассета и, для Collect, при отсутствии PNG; sample после прогона восстановлен. Базовый архив остался byte-for-byte с SHA-256 `4c8c85a1d36dcb61c9c63e9adc62a45512b9bf8b3e07e9b4ece046b98aea16ec`. Это тест упаковочного verifier с ранее собранными бинарниками, не свежая релизная сборка.
- `cargo fmt --all -- --check`, parser трёх PowerShell-скриптов и `check-docs.ps1` PASS (15 Markdown, 369 file links, 7 JSON). Target 6 873 960 501 bytes; workspace Cargo тесты, CI, Linux, native GPU/аудио не запускались. A2 инструмент готов, но cross-platform gate всё ещё unverified.

## B1/B2: диагностика текущих Rust-типов без registry — 2026-11-25

- На Windows rustc 1.99.0 (`b940084d7`) напрямую обработал **текущий** исходник с `--emit metadata --test -F unsafe-code`. Прямые `--extern` сопоставлены по точным dependency fingerprints прошлых `luxury-scene-f8d3e9d50ef7fb4f` и `luxury-mcp-d22e2a9c42cc1420`, без изменения Cargo-кеша или lockfile. Metadata PASS: unit target `luxury-scene`, integration `gateway_save` и unit target `luxury-mcp` с текущим metadata `luxury-scene`. Это проверка типов и макросов (включая тестовые ветки Windows), не Cargo verify, не запуск тестов и не проверка player process tests.
- Полная попытка линковки Scene test завершилась `LNK1181` на `windows.0.53.0.lib`. HEAD к static.crates.io отвечает; скачивание закреплённого `windows_x86_64_msvc 0.52.6` прервалось на 16 384 из 832 564 bytes, файл не использовался. Нужны полные проверенные native import libs или нормальный offline Cargo cache. `target` 6 873 960 501 → 6 880 121 711 bytes, диагностика в том же `target`, кеш не очищался.

## B1/B2: Windows-регрессии текущего исходника выполнены — 2026-11-25

- Два закреплённых архива `windows_x86_64_msvc` 0.52.6 и 0.53.1 получены с static.crates.io; SHA-256 обоих совпал с `Cargo.lock`. Извлечены только нужные import libraries в локальный диагностический каталог внутри единственного `target`. Глобальный Cargo-кеш не менялся.
- Rust 1.99.0/MSVC, Windows: исходники `luxury-scene` и `luxury-mcp` собраны напрямую с `rustc --test`, `-F unsafe-code`, `-L dependency` и `--extern` по совпавшим историческим dependency fingerprints. Три новых тестовых бинарника запущены с `--test-threads=1`: **40 Scene unit + 12 gateway_save integration + 26 MCP unit = 78 PASS**, 0 failed/ignored. Включены обе инъекции ошибок сохранения, коллизии backup, отказ save во время play, сравнение decoded JSON keys и границы LF/CRLF. Это проверка текущего исходника на Windows с готовыми сторонними rlibs, не новый Cargo build и не полный workspace verify.
- Target: 6 880 121 711 bytes до получения библиотек, 6 892 224 455 до компиляции, 6 943 892 687 после. Player process tests, свежие release packages, Linux и native GPU/audio всё ещё не подтверждены.

## B2: stdio-процессы на заново собранном Windows-плеере — 2026-11-25

- Первая диагностическая конфигурация по fingerprint `luxury-player-632db6541685a0cb` неполна (`kira` rlib отсутствует). Для сборки выбран полный исторический набор зависимостей `luxury-player-1600f77d1f1c9e5c`: внешние Rust-библиотеки совпали по fingerprint, native import libraries взяты из ранее сверенных lockfile архивов. Локальные `luxury-*` crates, включая player, заново скомпилированы из текущего исходника через Windows rustc 1.99.0/MSVC с `-F unsafe-code`.
- Новый player использован в [mcp_stdio](../../apps/player/tests/mcp_stdio.rs): **11 passed, 0 failed/ignored**, 5,72 s с `--test-threads=1`. Сюда входят exact-cap LF/CRLF, отказ на незавершённом кадре, escaped duplicate, освобождение owner, скрытые write-команды и read-only CLI. Не Cargo verify, не release и не GPU: только процессные stdio сценарии на Windows. `target` до/после 6 943 892 687 → 7 059 804 341 bytes (~6,575 GiB).

## A3: headless Collect из архива с плеером текущего исходника — 2026-11-25

- Windows: на диагностическом плеере из предыдущего раунда (`rustc 1.99.0/MSVC`, SHA-256 `9ac4436dc965641c1cf300cdd02671957d6d2f46300c32f7d0b49ffd90637bbe`) заново собраны и запущены `runtime_cli`, `query_cli`, `owner_cli`, `project_cli`: **10 + 2 + 1 + 1 = 14 PASS**. Включены 2D Collect, headless 3D с коллизией/анимацией, запросы авторинга и отказ на невалидном проекте. Ни один прогон не открывал окно.
- [Упаковщик](../../tools/package-player.ps1) в временной фикстуре упаковал этот EXE с Collect; build-wrapper был заменён в фикстуре проверкой аргументов, поэтому это **не Cargo release**. [Архивная проверка](../../tools/test-archive.ps1) прошла: `PassedCases=2`, подмена байта и отсутствие PNG отклонены. ZIP 6 620 453 bytes, SHA-256 `cc8d4a98c26dc0f74b4ed6884bf75a35a78e4343e4b6bde79794d3e7c50e8a41`. Теперь headless архивный сценарий подтверждён с текущим исходником, а не только с историческим EXE. Target до/после 7 059 804 341 → 7 079 724 213 bytes (~6,594 GiB). Свежий Cargo release, Linux, окно/GPU и аудио не проверены.

## M1/M3: свежий Windows release archive и Cargo verify — 2026-11-25

- После восстановления locked Cargo cache (`cargo fetch --locked`, Windows/MSVC, Rust 1.99.0) выполнен настоящий `./tools/build.ps1 -Action verify`: fmt/check/clippy/test/headless прошли, включая workspace tests; GPU-тесты ожидаемо ignored без явного backend. Release build `luxury-player` прошёл через wrapper (`optimized + debuginfo`, 2m10s).
- Создан свежий Windows ZIP с `-IncludeCollect`: `dev-00f31ed0aae04288bf2e730afcdcce01.zip`, 4 508 706 bytes, SHA-256 `871819c85f5cb3e15c3c94b793e0eb842b79e89de26b17c44756496f7e6af5c2`; release EXE SHA-256 `2e43063083da1826e63c39988af4c11fd1cfc91089866e8ccac5c89bb5414b62`. [test-archive](../../tools/test-archive.ps1) подтвердил lock hash, headless help/Collect, отказ подмены байта и отсутствующей PNG. Это первый fresh release archive PASS на Windows, без GPU/window/audio.
- `target` после release: 7 531 GiB / 8 086 871 119 bytes (ниже stop 12 GiB; warning 8 GiB ещё не пересечён? значение близко — дальнейшие тяжёлые сборки отслеживать). Linux, native present, GPU and audio остаются открыты.

## M1: свежий Windows native smoke DX12 + Vulkan — 2026-11-25

- Извлечён свежий release ZIP `dev-00f31ed0aae04288bf2e730afcdcce01.zip` и запущен [test-package](../../tools/test-package.ps1) с явными backend на Windows/RTX 3060. **DX12: 4/4 cases PASS**, GPU `NVIDIA GeForce RTX 3060`, backend `Dx12`, driver `32.0.16.2101`; лог содержит window init, resize 800×450, zero-size guard и 8 presented frames. **Vulkan: 4/4 cases PASS**, тот же GPU, backend `Vulkan`, driver info `621.01`; те же frame/resize/zero checks. Негативные missing/corrupt/oversized asset cases не дошли до GPU smoke.
- Это закрывает Windows M1 native smoke для объявленных DX12/Vulkan конфигураций свежего release archive, но не Linux, audio-device behavior, lifecycle minimize/restore, 15-minute gameplay или independent acceptance. Retained logs: DX12 12 444 388 bytes, Vulkan 12 444 390 bytes.

## M1: Linux runner check — 2026-11-25

- На текущем хосте `wsl --list --verbose` показывает Ubuntu и docker-desktop в состоянии Stopped; backing `ext4.vhdx` для Ubuntu отсутствует. `bash` и Windows tar доступны, но Linux `ldd`, Cargo/rustc и рабочий Linux filesystem отсутствуют. Поэтому Linux archive/present gate не подменяется запуском Windows tools. Следующий реальный шаг требует Linux runner или восстановленного WSL disk; исходники и CI workflow уже готовы к запуску.

## A3: packaged headless soak — 2026-11-25

- Добавлен [soak-headless.ps1](../../tools/soak-headless.ps1): 20 циклов Collect из распакованного свежего Windows release, каждый с отдельным CWD и 15 s deadline, `status=won`, `goals=2/2`, restart reset и проверкой SHA-256 sample files до/после. **20/20 PASS**, проект не изменился; stderr пуст, окно/GPU/audio не запускались. Первый запуск выявил ошибку слишком узкого regex в самом verifier; исправление проверено повторным полным прогоном.
- Это bounded CPU soak упаковочного/gameplay path, не 15-minute native user playthrough и не audio/no-device acceptance. Windows fresh release + DX12/Vulkan smoke остаются подтверждены выше; Linux и native gameplay/audio остаются открыты.

## M3: свежий Windows native Collect smoke — 2026-11-25

- [test-package](../../tools/test-package.ps1) получил `-NativeCollect`: bounded native smoke запускает `--smoke --backend <backend> --project samples/collect-project`, требует `event=project_presentation_ready` и обычный smoke frame/resize/zero-size. На свежем Windows release ZIP прогнан **DX12 и Vulkan, по 5/5 cases PASS** (valid native Collect, missing/corrupt/oversized negatives и native frame), поверх уже проверенного базового smoke. Это подтверждает, что свежий архив реально строит 2D project presentation на GPU; это не 15-minute playthrough и не audio acceptance.
- Первый запуск выявил ошибку только в счётчике verifier (`SwitchParameter` cast), исправлен и повторён с полным PASS. Логи сохранены в TEMP. Linux, audio/no-device, focus/minimize lifecycle и независимая acceptance остаются открыты.

## M3/M5: offscreen GPU game + HUD frame acceptance — 2026-11-25

- Запущен ignored GPU test `game_and_hud_frames_render_pause_and_restart_on_gpu` из текущего Cargo workspace без окна: **DX12 PASS** и **Vulkan PASS** на NVIDIA GeForce RTX 3060. Оба прогона проверили playing (`lit=9681`, HUD 39 quads), won (`frames=64`, `lit=10011`, HUD 61 quads, status=Won), restart (`lit=9681`) и отличие paused кадра. DX12 driver `32.0.16.2101`; Vulkan driver info `621.01`.
- Это укрепляет GPU-путь HUD/game rules и backend parity, но offscreen readback не заменяет native window/present, 15-minute input/focus/audio acceptance или Linux. Target остаётся ниже stop threshold; runtime smoke/docs продолжаются.

## M7: glTF/PBR GPU backend split — 2026-11-25

- Ignored `gltf_mesh_gpu` tests on current Cargo workspace: **DX12 2/2 PASS** (textured/lit/depth glTF and PBR linear→sRGB/texture fallback; output includes smooth/rough and metal/dielectric responses), RTX 3060 driver `32.0.16.2101`.
- Initial Vulkan run without serialized harness execution crashed with Windows `0xc0000005 STATUS_ACCESS_VIOLATION` after the textured test; the PBR test was independently PASS. Serial execution avoids the observed failure on this configuration; the underlying cause was not isolated. Re-run with `--test-threads=1`: **Vulkan 2/2 PASS** (textured/depth + PBR linear 0.5→188, 0.04→56, 1→255, metal/dielectric, smooth/rough), RTX 3060 driver info `621.01`. DX12 rerun with the same serialized command: **2/2 PASS**, RTX 3060 driver `32.0.16.2101`, same response assertions. The command is now the required reproducible invocation for this suite. Directional shadow is still absent/unverified.

## M7: 3D authored scene GPU parity — 2025-11-26

- Serialized ignored `scene3d_render` GPU test: **DX12 PASS** and **Vulkan PASS** on RTX 3060, drivers `32.0.16.2101` / `621.01`. Authored 3D scene frame follows character: centre pixel `[196,104,66,255]` → `[149,155,167,255]`, red silhouette width 36 → 52. This is offscreen render/readback, not native 3D window, shadow, Linux or packaged 3D acceptance.

## M7: 3D playable GPU parity — 2025-11-26

- Serialized ignored `cube3d_playable_gpu` test: **DX12 PASS + Vulkan PASS** on RTX 3060, drivers `32.0.16.2101` / `621.01`. Both verify landing/jump apex 2.249 m, walk/win at x≈3.040, freeze/restart, HUD pause/win, goal disappearance/restart, follow-camera reduced-motion snap and easing. DX12/Vulkan output matched the expected authored pixel assertions. This remains offscreen GPU evidence; native 3D window, Linux, audio and directional shadow are open.

## M5: HUD text scaling GPU parity — 2025-11-26

- Serialized ignored `hud_text_scales_with_the_accessibility_setting_on_gpu`: **DX12 PASS + Vulkan PASS** on RTX 3060, drivers `32.0.16.2101` / `621.01`, at 512×288 and 1280×720 with scales 0.75/1/2. Bounds assertions pass; this confirms offscreen rendering behavior, not native DPI, keyboard focus or screen-reader acceptance.

## M3: archive-native Collect command — 2025-11-26

- [test-archive](../../tools/test-archive.ps1) получил `-NativeCollect -Backend`; он сохраняет headless проверки и затем запускает пять случаев на свежем ZIP: valid native Collect, missing/corrupt/oversized negatives и project presentation smoke. Fresh Windows archive `dev-00f31ed0aae04288bf2e730afcdcce01.zip` прошёл **DX12 5/5 и Vulkan 5/5**, lock hash и archive SHA-256 `871819c85f5cb3e15c3c94b793e0eb842b79e89de26b17c44756496f7e6af5c2` совпали. Это удобная воспроизводимая команда для GPU стенда; не 15-minute playthrough/audio/no-device.

## M3: native Collect audio-ready observation — 2025-11-26

- Retained fresh Windows archive-native Collect logs show `event=audio_ready muted=false volume=1` before GPU init for both DX12 and Vulkan; project presentation, sprites upload, smoke pass and playback metrics are also present. This observes an available default audio device on the current machine, not no-device fallback or a 15-minute audio/gameplay run. Audio asset pipeline/music remains out of scope.

## A3: packaged CPU soak 900 cycles — 2026-11-26

- `soak-headless.ps1 -Cycles 900` на свежем Windows Collect release archive: **900/900 PASS**, каждый запуск завершился win/restart в пределах 15 s, sample SHA-256 до/после совпал; окно/GPU/audio не запускались. Это проверяет повторную работу CPU gameplay и чтение из пакета, но не 15 минут реального времени и не устойчивость native render/audio.

## M3: оконный запуск без открытия аудиоустройства — 2026-11-26

- Плеер принимает `--no-audio` только для оконного `--project`. При запуске не создаёт аудиобэкенд, пишет `event=audio_disabled reason=cli` и не меняет сохранённый mute. Unit tests проверяют допустимый режим, повторы и отказ для headless/MCP.
- Windows: полный `build.ps1 -Action verify` PASS, включая fmt, check, Clippy и workspace tests. Свежий release ZIP с Collect (4 508 516 bytes, SHA-256 `53e1a0ce0a809564929b86fef2f87a748a0bc9545c5b027abbae0f48568bfd10`) прошёл headless round-trip и отрицательные сценарии. DX12 smoke из копии вне checkout с `--no-audio` подтвердил `audio_disabled` без `audio_ready`/`audio_unavailable`, 8 кадров, resize и zero-size guard. `target` до/после 8 086 871 119 → 8 086 883 407 bytes (7,531 GiB). Это явное отключение звука, не тест отказа CPAL, слышимости cues или 15-минутной приёмки.

## M3: автоматизированная оконная проверка отключённого аудио — 2026-11-26

- [test-package](../../tools/test-package.ps1) принимает `-NoAudio` только с `-NativeCollect`, проверяет точный сигнал `audio_disabled` и отсутствие попытки открыть устройство по событиям `audio_ready`/`audio_unavailable`. Неполный Collect и сочетание native/headless отклоняются до запуска. Дочерние процессы получают отдельный путь настроек во временной папке.
- Windows/Vulkan: свежий release с `--no-audio` прошёл 5/5 пакетных проверок, включая GPU Collect без открытия аудио, временный файл настроек не создан. Некорректные сочетания флагов отклонены. `target` не менялся (8 086 883 407 bytes). Отказ CPAL и слышимость не проверены.

## M7: поправки прямого освещения GGX — 2026-11-26

- [Mesh WGSL](../../crates/luxury-render/src/mesh.wgsl) учитывает `N·L` в зеркальном вкладе ровно один раз после сокращения знаменателя; diffuse сохраняет свой множитель. Нулевая authored roughness теперь рендерится с минимальной шириной блика `0.045`, без изменения glTF-данных. Устойчивая запись знаменателя GGX сохраняет вклад `a²` при `N·H≈1`.
- [GPU-регрессия](../../apps/player/tests/gltf_mesh_gpu.rs): RTX 3060, последовательные DX12 + Vulkan, по 2/2 PASS. Белый металл при `N·L=0.25` дал sRGB 50 на обоих backend (аналитический эталон; прежнее двойное умножение дало бы около 22); `roughness=0` совпала с `0.045`, блик сохранился. Старое эмпирическое сравнение яркости металла и диэлектрика заменено проверкой расчётного значения металла и отдельным сравнением diffuse. Полный `build.ps1 -Action verify` PASS; `target` 8 086 883 407 → 8 087 063 031 bytes. Это offscreen-срез, не directional shadow, Linux или нативная 3D-приёмка.

## M7: первая карта направленной тени — 2026-11-26

- [Offscreen renderer](../../crates/luxury-render/src/offscreen.rs) получил опциональную карту направленной тени. Depth-only pass использует те же мировые вершины и индексы, что и цветовой pass. Меши отбрасывают и принимают жёсткую тень; она ослабляет только прямой свет, за пределами объёма свет остаётся. Спрайты/AABB и HUD не участвуют; старые функции рендера без тени сохранены. Размер карты ограничен 2048 и лимитом устройства, transform/bias валидируются до выделения GPU-ресурсов.
- [Пиксельный тест](../../apps/player/tests/directional_shadow_gpu.rs), Windows RTX 3060: **DX12 PASS / Vulkan PASS**, последовательно, карта 512×512, bias 0.002. Контроль без тени: sRGB 148; под тенью: 97, что соответствует ambient. Перемещение caster затеняет новую точку, возвращает старую к 148 и не меняет контрольную область. `target` после адресного GPU-прогона 8 117 297 146 bytes (7,560 GiB). Linux, native 3D presentation, authored shadow settings и интеграция с sample не подтверждены.

## M7: автоматический объём направленной тени — 2026-11-26

- [Player mesh module](../../crates/luxury-runtime/src/scene3d_meshes/mod.rs) вычисляет ортографический light-space объём по тем же мировым вершинам, которые передаются в цветовой кадр: учитывает позу, поддерживает вертикальное направление света и добавляет поля для плоской геометрии. Пустой набор, нулевое направление и нечисловые координаты отклоняются. Размер карты 512, bias 0.002; стабилизации проекции во времени нет.
- [Регрессия](../../apps/player/tests/directional_shadow_gpu.rs) использует автоматически рассчитанный объём вместо ручной матрицы. CPU-тест проверил попадание смещённой геометрии в clip volume и отказ на плохих входах; оба GPU прогона на RTX 3060 (DX12 и Vulkan) подтвердили перемещение тени, фон 97 под тенью и 148 вне её. `target` 8 119 117 461 → 8 119 388 327 bytes. Подключение к оконному плееру и игровому образцу пока не выполнено.

## M7: тень от импортированного glTF — 2026-11-26

- [GPU-регрессия](../../apps/player/tests/directional_shadow_gpu.rs) загружает существующий [glTF-проект](../../samples/gltf-triangle-project/luxury.project.json), меняет расстановку только в копии DTO в памяти и валидирует сцену. Два authored binding → `World3D` → `mesh_frames`/`mesh_lighting` → автоматический shadow fit → кадр. Первый fixture не дал тени: после подгонки под тело меш-приёмник оказался слишком мал и не пересекался с проекцией. После исправления расстановки Windows RTX 3060 DX12 и Vulkan дали по 36 пикселей с падением красного канала не менее 8, максимум 30. Контроль рендерит ту же сцену без shadow pass; исходный sample не изменён.
- Адресные GPU-тесты PASS последовательно на обоих backend; `target` до первого прогона 8 119 380 841 → 8 125 406 639 bytes. Это интеграция существующего импорта и авторских привязок в offscreen тесте; команды оконного плеера и Linux пока не задействованы.

## M7: walk/idle по фактическому движению — 2026-11-26

- [3D CLI](../../apps/player/src/main.rs) теперь меняет вес walk по горизонтальному смещению после physics step, а не по удерживаемой клавише. CPU-тест на копии Cube3D: ходьба набирает вес 1, удержание движения у стены даёт 0, вертикальный прыжок вес не увеличивает. После победы та же логика плавно возвращает idle.
- Полный Windows workspace `verify` PASS (включая Clippy и CLI-регрессии 2D/3D); первый запуск нашёл lint в offscreen-тесте тени, исправлено без изменения критериев пикселей. `target` 8 125 406 639 → 8 130 858 449 bytes. Это шаг к общей оконной сессии 3D, не native gameplay.

## M7: общая CPU-сессия 3D — 2026-11-26

- [PlaySession3D](../../crates/luxury-runtime/src/play3d.rs) владеет `World3D`, визуальным поворотом и весом walk, получает явно подаваемые шаги по 10 ms, при restart сбрасывает физику и состояние анимации. `--simulate-game3d` использует этот модуль; отдельная ветка для terminal pose удалена. Сохранены диагностические значения завершённой попытки до restart.
- CPU-регрессия проверяет walk/idle у стены, вертикальный прыжок и сброс yaw/weight/tick. Windows workspace verify PASS (`target` 8 130 858 449 → 8 131 107 499 bytes). Следующий срез: bounded frame-time accumulator и доставка jump edge, затем подключение сессии к оконному рендеру. Само окно 3D ещё не запускается.

## M7: время кадра и одноразовый прыжок в 3D-сессии — 2026-11-26

- [PlaySession3D](../../crates/luxury-runtime/src/play3d.rs) использует существующий `luxury_core::FixedClock`: 10 ms шаг, предел кадра 100 ms и не более 8 шагов; возвращает отброшенное время. Прыжок поступает как одноразовое нажатие без повторов, сохраняется до следующего тика и потребляется один раз. При сбросе ввода и рестарте сбрасываются дробное время и ожидающий прыжок. `--simulate-game3d` работает через тот же `advance`. В lockfile добавлена только связь с существующим локальным крейтом.
- Windows `build.ps1 -Action verify` PASS. CPU-тесты: разбитый кадр с прыжком даёт ту же траекторию, что одиночное нажатие на фиксированном тике; перегрузка 250 ms даёт 8 шагов и 170 ms отброшенного времени. `target` 8 131 107 499 → 8 473 942 187 bytes (~7,892 GiB). Окно и клавиатурные события ещё не подключены к 3D-сессии.

## M7: события клавиатуры для 3D — 2026-11-26

- [MovementKeys](../../apps/player/src/movement.rs) выдаёт 3D snapshot: A/D по X, W/S по −Z/+Z, Space — одноразовое событие без autorepeat и синтетических нажатий восстановления фокуса. `clear` сбрасывает и удерживаемые клавиши, и ожидающий прыжок. Это тестируемая подготовка адаптера, пока не подключённая к нативному 3D-циклу.
- Оконные P/R/M в существующем 2D-режиме перестали срабатывать на авто-повтор и синтетические события. Физическое/логическое назначение клавиш и резервный Escape сохранены. Windows workspace verify PASS, новый тест ввода прошёл. `target` 8 473 942 187 → 8 476 014 057 bytes (~7,894 GiB); окно в этом раунде не запускалось.

## M7: первый оконный 3D frame path — 2026-11-26

- [Renderer::render_3d](../../crates/luxury-render/src/lib.rs) добавлен на surface lifecycle: boxes/mesh/shadow/HUD используют shared depth и тот же scene encoder, что offscreen; 3D limits: 4096² depth, 64 draws, 131072 vertices, 393216 indices, 64 MiB textures. 2D renderer path не изменён. CPU check/build player PASS после интеграции.
- [Native player](../../apps/player/src/main.rs) получил `scene3d` project branch: `PlaySession3D` строит frame, renderer вызывает `render_3d`, keyboard movement/jump/pause/restart paths подключены. Следующий native smoke после wiring прошёл DX12/Vulkan; подробные свежие release-surface результаты записаны ниже. Это wiring slice, не полноценный пользовательский 3D acceptance.

## M7: native 3D smoke DX12/Vulkan — 2026-11-26

- Свежий dev player с новым `scene3d` оконным branch запущен на `samples/gltf-walk-project`: **DX12 exit 0 и Vulkan exit 0** на RTX 3060, drivers `32.0.16.2101` / `621.01`. Оба лога показывают `event=project_3d_ready meshes=2 box_quads=18`, `window_ready`, zero-size guard, resize 800×450, `smoke_pass frames=8`, и playback metrics. Это первый native 3D surface smoke, но не полноценное прохождение в окне: smoke завершает игру после восьми кадров, native 3D input/focus/audio/long play остаются открыты.

## M7: общая 3D-сессия подключена к native surface — 2026-11-26

- `PlaySession3D` теперь используется оконным `scene3d` branch: fixed-clock `advance`, held movement, one-shot Space edge, pause/restart/reset и кадр boxes+meshes+HUD+optional shadow идут через общий API. Первая native DX12 smoke после интеграции прошла на `gltf-walk-project`: project_3d_ready, GPU/window, resize 800×450, zero-size guard, 8 frames, exit 0. Workspace verify PASS.
- Это соединяет общую CPU-сессию с surface renderer, но smoke ограничен восемью кадрами; полноценный native 3D playthrough, long input/focus/audio, Linux и independent acceptance остаются открыты.

## Native smoke: ручной запуск 2D и 3D — 2026-11-26

- По прямому запросу пользователя запущены оба актуальных debug-плеяра с окном и DX12 на RTX 3060, по 8 секунд каждый, затем процессы остановлены владельцем smoke-run. **2D Collect:** `project_presentation_ready textures=1 quads=4`, `audio_ready`, `window_ready`, resize, `game_status=playing`. **3D glTF Walk:** `project_3d_ready meshes=2 box_quads=18`, `window_ready`, resize, `game3d_status=playing`. Оба завершили GPU init без ошибки; это ручной короткий smoke, не 15-minute gameplay/lifecycle acceptance.

## Native long-run probe — 2026-11-26

- Попытка 30-секундного native 2D run через `target/debug/luxury-player.exe --project samples/collect-project --backend dx12` достигла окна, но не завершилась сама за 30 s; smoke-runner принудительно остановил только запущенный им процесс. Это ожидаемо для обычного игрового режима (он ждёт пользовательского выхода), поэтому не является failure приложения и не является 15-minute acceptance. Полные readiness/resize/audio уже подтверждены коротким smoke выше.

## M3: свежий release archive после native 3D wiring — 2026-11-26

- После подключения оконной `PlaySession3D` собран новый Cargo release и архив с Collect: `dev-625a1bb813dd43e79d22dc0bc2f122af.zip`, 4 548 518 bytes, SHA-256 `460abc70cf3889dfb19872d6f8c4c42b66717d0fd2a855c4fdf11acb7ecc4a55`. `test-archive -RequireCollect -NativeCollect -Backend dx12` прошёл **5/5** (help, CPU collect, native Collect frame, 3 asset negatives). В verifier исправлен возврат `PassedCases` native branch и повторён положительный прогон.
- Полная release сборка перед архивом прошла через wrapper; Linux/native long gameplay/audio/accessibility остаются открыты. Target 8 483 GiB близок к warning threshold, очистка не выполнялась.

## M7: fresh release native 3D smoke DX12/Vulkan — 2026-11-26

- `target/release/luxury-player.exe` из свежей release сборки запущен на `samples/gltf-walk-project`: **DX12 exit 0 + Vulkan exit 0** на RTX 3060 (`32.0.16.2101` / `621.01`). Оба режима сообщили `project_3d_ready meshes=2 box_quads=18`, window/resize, zero-size guard, `smoke_pass frames=8` и playback metrics. Это fresh release native 3D smoke, но не длительное native gameplay, Linux или аудио acceptance.

## Linux runner verify — 2026-11-26

- Docker `rust:1.99.0-bookworm` pinned exact Rust `1.99.0 (b940084d7)`, Debian bookworm, pkg-config and `libasound2-dev` ran the Linux workspace checks against the current source. `cargo check --locked --workspace --all-targets` passed; `cargo test --locked --workspace` passed (platform-specific Windows owner/save tests correctly omitted, Linux tests passed); `cargo run --locked -p luxury-headless` passed. GPU tests remained ignored without Linux GPU; native archive/present still requires a Linux desktop/runner. This is the first verified Linux headless correctness gate.

## Linux runner recheck — 2026-11-26

- Повторная проверка: WSL Ubuntu/docker-desktop остаются Stopped и backing Ubuntu disk отсутствует; Docker Engine `29.8.0` доступен, но локальный image cache пуст. Не выполнял implicit image pull/install: это изменило бы окружение и могло бы создать отдельный build/cache budget. Linux gate остаётся unverified; CI workflow и `test-archive` готовы для disposable Linux runner.

## Linux disposable runner attempt — 2026-11-26

- Docker `rust:1.99-bookworm` pulled successfully (digest `sha256:e6f2cff35d0f309acf8433b4f05878ed77092602c5065cc81801177da0bb3a9c`) and ALSA/pkg-config packages were available. First container invocation revealed the image's default PATH omitted `/usr/local/cargo/bin`; fixed invocation used absolute Cargo paths.
- The image only had Rust 1.99.1 installed and rustup began auto-installing the pinned 1.99.0 Linux toolchain during verification. The long run was stopped instead of accepting an unpinned/implicitly downloaded environment; no Linux PASS is claimed. A true preloaded 1.99.0 Linux runner or CI execution is still required; the image currently lists only `1.99.1-x86_64-unknown-linux-gnu`.

## Linux release staging — 2026-11-26

- Exact Rust 1.99.0 Linux image подтвердил headless workspace check/test после platform cfg исправлений (см. ниже); попытка запустить PowerShell packager в том же образе остановилась до сборки, потому что Debian image не содержит `powershell` package в стандартных репозиториях. Добавлен [bash Linux packager](../../tools/package-player-linux.sh), зеркалящий manifest v1, release build, executable mode, optional Collect и tar.gz. Его shell/Python source sanity PASS; фактический Linux tar round-trip требует запуска скрипта в том же pinned image и Linux verifier/ldd runner.

## A2: Linux tar.gz staging and headless archive launch — 2026-11-26

- Pinned `rust:1.99.0-bookworm` produced Linux release `dist/linux-current.tar.gz` with Collect using [package-player-linux.sh](../../tools/package-player-linux.sh). Archive: 13 061 272 bytes, SHA-256 `1e04dc4fde84111e28c38a50cf8b7b471c8386b3b30798ea0918d5bfac9987d0`.
- Tar listing confirms one top-level directory, `luxury-player` mode `-rwxr-xr-x`, manifest, asset and three Collect files. In the same pinned image with `libasound2`, `ldd` reports all shared libraries resolved, the manifest platform is `linux`, its `Cargo.lock` SHA-256 matches the checkout, all 6 expected files (including Collect) are present, and extracted `./luxury-player --help` exits 0. This is the first Linux release archive + executable-bit + ldd/headless launch evidence. Linux Vulkan/window/audio and full `test-package.ps1` PowerShell verifier remain unrun in this container.

- Дополнительный Linux-прогон того же архива (digest сверён): в одноразовом Debian bookworm контейнере с `libasound2`, из `/` и с системным `PATH`, распакованный плеер выполнил `--simulate-game` за отведённые 15 s. Победа за 101 тик, 2/2 цели, после рестарта 0/2 и tick 0. SHA-256 трёх файлов образца до и после совпали. Cargo и окно/GPU/audio не запускались.

## Linux native GPU availability check — 2026-11-26

- Pinned Linux container has no Vulkan diagnostic tool and no `/dev/dri` device; Docker GPU runtime invocation produced no GPU device. Therefore Linux Vulkan/native surface smoke cannot be faked from this host. Linux archive/ldd/headless gate is verified; Linux GPU/audio desktop acceptance requires a host runner with Vulkan driver and display/audio device.

## Build budget after Linux container work — 2026-11-26

- Единственный shared `target` после Linux release build/test вырос до 12 112 050 847 bytes (11.28 GiB), выше warning 8 GiB и ниже stop 12 GiB. Больше тяжёлых сборок без адресного обслуживания не запускать; полный `cargo clean` не выполнялся и не разрешён автоматически. Linux archive digest остаётся `1e04dc4fde84111e28c38a50cf8b7b471c8386b3b30798ea0918d5bfac9987d0`.

## Linux: Vulkan на виртуальном X11 и реальный отказ аудио — 2026-11-26

- Проверен распакованный Linux Collect release с SHA-256 `1e04dc4fde84111e28c38a50cf8b7b471c8386b3b30798ea0918d5bfac9987d0`. В одноразовом Debian bookworm контейнере `Xvfb` + Mesa 22.3.6 (`llvmpipe`, CPU Vulkan) оконный smoke показал 8 кадров, resize 800×450 и zero-size guard, exit 0. Без звукового устройства CPAL вернул `DeviceNotAvailable`; плеер сообщил `audio_unavailable` и продолжил показ **без `--no-audio`**. Это реальный fallback устройства в Linux, но не аппаратный Vulkan, реальный дисплей, слышимость сигналов или пользовательское прохождение.
- [Bash-упаковщик](../../tools/package-player-linux.sh) больше не скачивает зависимости сам и берёт clear asset из исходников, а не из ранее заполненного `target/release/assets`. В сетево изолированной фикстуре с ранее собранным ELF и заглушкой Cargo проверены базовый пакет и Collect, относительный путь с пробелами из другой папки, режимы 0755/0644, содержание внешнего ассета, отказ при перезаписи и неверном флаге. Cargo и новые сборки не запускались.

## M4: конфликт сохранения виден в инспекторе — 2026-11-26

- [Headless egui](../../apps/editor/src/main.rs) показывает предупреждение после `FileConflict` и сохраняет его до успешного явного Save. Gateway остаётся единственным путём записи; нет force-save, автоматического retry или reload.
- Windows `build.ps1 -Action test -Package luxury-egui-spike`: 4/4 PASS. Регрессия через UI сохраняет selection, правки, dirty, ревизии и undo при внешнем изменении, сверяет внешние байты, затем после восстановления исходных байтов тестом подтверждает явный Save и повторное открытие. Один `target`: 12 112 050 847 → 12 138 557 719 bytes. Нативный редактор и доступность этим тестом не подтверждены.

## M4: последовательная отмена в инспекторе — 2026-11-26

- [Прототип редактора](../../apps/editor/src/main.rs) больше не выводит undo ID из номера ревизии. Он берёт ID верхней записи из [gateway](../../crates/luxury-scene/src/gateway/mod.rs) и передаёт его вместе с ревизией кадра; правила проверки команд не изменились, MCP не расширен. Регрессия: две правки и два клика Undo восстановили обе версии, при этом ревизия продолжала расти.
- Windows: тесты `luxury-egui-spike` 5/5, адресный Clippy PASS; `target` 12 138 557 719 → 12 157 599 675 bytes (11,323 GiB). Проверен headless UI, не нативное окно и не независимая приёмка.

## M4: инспектор синхронизируется после Undo — 2026-11-26

- [Прототип egui](../../apps/editor/src/main.rs) после успешной отмены перечитывает поля выделенного объекта из gateway; если объекта больше нет, сбрасывает выделение и буферы. После отказа состояние инспектора не меняется. Существующая регрессия двух Undo теперь проверяет и значение поля инспектора на каждом шаге. Windows: 5/5 тестов и `fmt` PASS; `target` 12 157 599 675 → 12 157 600 186 bytes. Native UI не запускался.

## M4: реальный проект в headless-прототипе — 2026-11-26

- [Прототип](../../apps/editor/src/main.rs) принимает `--headless-check --project <root>`: открывает проект 2D через ProjectOwner, меняет имя в памяти через GUI gateway и нажимает отрисованный Undo через egui input. Сравнивает восстановленный DTO и поля инспектора. Сценарий не вызывает Save, не создаёт окно; owner может оставить штатный lock-файл.
- На Windows два последовательных процесса из внешнего CWD успешно открыли одну копию sprite-project по относительному пути с пробелом и кириллицей: `event=editor_headless_pass edit=true undo=true dirty=false`. Повторный захват успешен, SHA-256 трёх проектных файлов неизменны, новых файлов кроме lock нет. Адресная сборка и 5/5 тестов PASS; `target` 12 157 600 186 → 12 189 174 702 bytes. Это автоматизированная проверка, не нативный редактор.

## M4: оконный проход для интерфейса редактора — 2026-11-26

- [Renderer](../../crates/luxury-render/src/lib.rs) получил `render_with_overlay`: внешний интерфейс может записать дополнительный проход после 2D-сцены в тот же encoder, используя device/queue, формат и физический размер уже полученного кадра. Не полученный кадр не вызывает callback; ошибка callback отменяет этот кадр до submit/present. Обычные 2D/3D вызовы проходят тот же surface lifecycle без дополнительной отрисовки. Новых зависимостей нет. Это интерфейс подключения, не интегрированный egui и не доказательство работы окна. Windows `check -p luxury-core`, `check -p luxury-player` и workspace `fmt` PASS; `target` 12 189 176 662 → 12 189 181 423 bytes.

## M4: egui 0.35 dependency probe preparation — 2026-11-26

- Isolated probe was intentionally kept outside workspace/target. First `cargo tree --locked` attempt refused because the temporary probe had no generated lockfile; no workspace lockfile or target changed. Existing registry metadata already established the candidate versions and graph constraints (`egui/egui-wgpu/egui-winit 0.35.0`, `wgpu 29.0.4`, `winit 0.30.13`); next isolated run must generate its own lock first, then rerun `cargo tree --locked` only as a dependency-resolution probe. No adapter was added to the engine.

## M4: egui 0.35 graph probe завершён — 2026-11-26

- Изолированный temporary manifest с exact `egui/egui-wgpu/egui-winit 0.35.0`, `wgpu 29.0.4` и `winit 0.30.13` получил собственный Cargo.lock. `cargo tree --locked` для Windows target показывает ровно одну логическую пару GPU/window пакетов; строки с `(*)` — повторные ссылки Cargo, не дополнительные версии. Graph probe не собирал crate, не менял workspace lockfile/manifest и не добавлял adapter к engine.
- Это подтверждает, что следующий native editor probe технически возможен без второго wgpu stack; лицензии/размер/реальная сборка и окно ещё требуют отдельного ограниченного среза. Target workspace не изменялся probe-операциями.

## M4: единый overlay seam подтверждён — 2026-11-26

- Поверхность теперь предоставляет host-owned `render_with_overlay` seam: callback получает уже захваченный кадр, общий `Device`/`Queue`, текущий `TextureView`, формат и размер, пишет в тот же `CommandEncoder`, после чего renderer сам submit/present. Ошибка callback не отправляет частично собранный кадр; suspended/occluded/outdated кадры не вызывают callback. `cargo check -p luxury-core`, `cargo check -p luxury-player`, workspace `fmt` PASS без новых зависимостей; `target` 12 189 176 662 → 12 189 181 423 bytes. Это готовит подключение egui 0.35, но egui не добавлен, окно не запускалось, native viewport не заявлен.

## M4: overlay seam адресная проверка — 2026-11-26

- Адресный `cargo check --offline --locked -p luxury-render` PASS после добавления overlay seam; `target` 12 189 181 423 → 12 189 390 591 bytes. Документация PASS. Существующий renderer API и 2D/3D paths не регрессировали по проверяемому compile gate; egui adapter и native window остаются отдельными.

- QUALITY/standalone матрица уточнена: virtual X11 + llvmpipe (`backend=Vulkan`, 8 frames, resize 800×450, zero-size guard) и `audio_unavailable` fallback — это автоматизированный Linux smoke, а не hardware/native desktop gate. Hardware Vulkan/display/audio и independent acceptance по-прежнему не подменяются контейнером.

## M4: процессная регрессия запуска редактора — 2026-11-26

- [CLI-тесты](../../apps/editor/src/tests.rs) различают help и ошибочные аргументы; на Windows два отдельных процесса выполняют headless edit/Undo на одной временной копии проекта из внешнего CWD (относительный путь с кириллицей и пробелом). Проверены точное событие успеха, повторное получение owner, побайтовая неизменность манифеста/сцены/текстуры и отсутствие новых файлов, кроме штатного lock. Это автоматизация прежнего ручного smoke, не нативное окно.
- Windows: `check -p luxury-core`, тесты `luxury-egui-spike` (5 unit + 2 CLI), `fmt`, адресный Clippy — PASS. `target`: 12 189 390 816 → 12 193 444 341 bytes (11,356 GiB); без новых зависимостей.

## M4: миграция headless egui spike на 0.35.0 — 2026-11-29

- [egui-spike](../../apps/editor/src/main.rs) и `Cargo.lock` обновлены до `egui =0.35.0` (без `egui-wgpu`/`egui-winit`): переход на `Context::run_ui`, `egui::Panel::{left,right}` и `max_passes = 1`. В тестах адаптирован `Ctrl+A` (`select_all_type_and_commit`), т.к. `egui 0.35` проверяет `last_click_pos` для double-click и добавляет `Modifiers::COMMAND + Key::A` в `TextEdit`.
- Проверено на Windows: `cargo tree --offline --locked --workspace -e normal` (ровно `egui v0.35.0`, `wgpu v29.0.4`, `winit v0.30.13`), `cargo metadata --offline --locked --filter-platform x86_64-pc-windows-msvc` (лицензии новых зависимостей пермиссивные: `MIT`/`Apache-2.0`/`Apache-2.0 OR GPL-2.0-only`, `epaint_default_fonts` прежний), `build.ps1 -Action fmt`, `-Action test -Package luxury-egui-spike` (5 unit + 2 CLI PASS), `-Action clippy -Package luxury-egui-spike` PASS. `target`: 12 564 243 345 → 12 565 229 593 bytes (11,702 GiB, предупреждение ≥8 GiB, до стопа 12 GiB ~305 MiB). Не проверено: `cargo check --workspace` и Linux после обновления lockfile, оконный адаптер и GPU presentation.

## M2/M3/M7: Проверка всех 6 sample-проектов (schema 3–6) — 2026-11-29

- Без новых сборок Cargo проверены все 6 образцов в `samples/` на `target\debug\luxury-player.exe` (сборки от 2026-11-29 11:57):
  - `--validate-project` и `--query-project`: **6/6 PASS** (`sprite-project` schema 3, `collect-project` schema 4, `cube3d-project` schema 5, `gltf-triangle-project` schema 6, `gltf-turner-project` schema 6, `gltf-walk-project` schema 6);
  - `--runtime-smoke`: **PASS** на `sprite-project` и `collect-project`;
  - `--simulate-game` (`collect-project`: `status=won`, `goals=2/2`, `restart_status=playing`): **PASS**;
  - `--simulate-game3d` (`cube3d-project`: `goals=1/1`; `gltf-walk-project`: `goals=1/1`, `clip=Walk`, `frames=2 vertices=6`): **PASS**.
- Размер `target` не изменился: **12,564 GiB (13 490 156 237 bytes)** (>12 GiB стоп-порог). Для следующих кодовых правок и release-пакетов требуется согласованная очистка кэша `target`.

## M3/M7/M8: 3-кратный воспроизводимый baseline (debug profile) и обновление сверки `QUALITY.md` — 2026-11-29

- Без сборок Cargo проведены 3-кратные замеры на Windows x64 (`NVIDIA GeForce RTX 3060`, `debug` профиль сборок от 2026-11-29 11:57; не заменяют `release`-замеры 60 FPS):
  - `luxury-player --simulate-game --project samples\collect-project`: медиана **479,81 ms** `[470,70; 586,63]`, Peak RSS **8,43 MiB**;
  - `luxury-player --simulate-game3d --project samples\gltf-walk-project`: медиана **349,00 ms** `[338,58; 368,78]`, Peak RSS **4,61 MiB**;
  - `luxury-egui-spike --headless-check --project samples\collect-project`: медиана **415,58 ms** `[414,49; 546,65]`, Peak RSS **15,86 MiB**;
  - Offscreen `game_frame_gpu` (DX12 / Vulkan): **1091,85 ms / 378,69 MiB** и **747,37 ms / 135,08 MiB**;
  - Offscreen `scene3d_mesh_playable_gpu` (10 тестов, DX12 / Vulkan): **10 656,95 ms / 675,95 MiB** и **4 451,58 ms / 273,50 MiB**;
  - Offscreen `directional_shadow_gpu` (DX12 / Vulkan): **1436,91 ms / 378,33 MiB** и **734,57 ms / 134,23 MiB**.
- Обновлена сводная таблица gates M1–M8 в [QUALITY.md](./QUALITY.md#сверка-exit-gates-m1m8-обновлено-2026-11-29); `./tools/check-docs.ps1` **PASS**. Размер `target` не изменился: **12,564 GiB (13 490 156 237 bytes)** (>12 GiB стоп-порога).

## M8: 20-цикловый 2D+3D headless soak и обновление `test-archive.ps1` / `BUILD.md` — 2026-11-29

- В [test-archive.ps1](../../tools/test-archive.ps1) добавлены `-RequireWalk3D`, `-NativeWalk3D` и негативная проверка отсутствующего `walk.gltf`; в [soak-headless.ps1](../../tools/soak-headless.ps1) добавлен `-IncludeWalk3D` (20+20 циклов `--simulate-game` + `--simulate-game3d` с контролем SHA-256 файлов). Оба скрипта прошли PowerShell AST parse check.
- Запущен `./tools/soak-headless.ps1 -Cycles 20 -IncludeWalk3D` на перенесённой копии `target\debug\luxury-player.exe` (сборки от 2026-11-29 11:57) во временном каталоге `%TEMP%\luxury-soak2d3d-...`: **PASS** (20 циклов 2D Collect + 20 циклов 3D Walk3D, 0 stderr, 0 мутаций файлов; окно/GPU/audio не открывались).
- Обновлён [BUILD.md](../dev/BUILD.md), `./tools/check-docs.ps1` **PASS**. Размер `target` не изменился: **12,564 GiB (13 490 156 237 bytes)** (>12 GiB).

## M3/M5/M7: Полная offscreen GPU-регрессия (17/17 тестов на DX12 и Vulkan) и синхронизация Linux-упаковщика — 2026-11-29

- Без новых сборок Cargo напрямую запущены все 7 скомпилированных 2026-11-29 11:57 GPU-тест-бинарей `luxury-player` (`game_frame_gpu`, `hud_scaling_gpu`, `cube3d_playable_gpu`, `cube3d_rules_gpu`, `gltf_mesh_gpu`, `directional_shadow_gpu`, `scene3d_mesh_playable_gpu`) последовательно (`--ignored --test-threads=1`) на **RTX 3060 DX12** и **RTX 3060 Vulkan**: **17/17 тестов PASS на DX12 и 17/17 тестов PASS на Vulkan** (`34/34`, 0 ошибок; размер `target` не изменился: **12,564 GiB / 13 490 156 237 bytes**).
- В [package-player-linux.sh](../../tools/package-player-linux.sh) добавлены необязательные аргументы `walk3d` и `notices` для паритета с [package-player.ps1](../../tools/package-player.ps1) (Linux-исполнение требует Linux-стенда).
- `./tools/check-docs.ps1` **PASS**. Открытыми остаются обслуживание кэша `target` (`> 12 GiB`), fallback `egui-spike --headless-check` на 3D-проекты, свежая упаковка release-архивов, нативная оконная/аудио-приёмка и Linux-стенд.

## M8/A1: Расширение packager/verifier для 3D (`-IncludeWalk3D`) и notices + relocated Unicode headless прогон — 2026-11-29

- В [package-player.ps1](../../tools/package-player.ps1) добавлены `-IncludeWalk3D` (`samples/gltf-walk-project` со всеми glTF/bin/png) и `-IncludeNotices` (`THIRD_PARTY_NOTICES.md`); в [test-package.ps1](../../tools/test-package.ps1) добавлены `-RequireWalk3D`, `-NativeWalk3D` и автоматическая проверка `walk3d` (`--simulate-game3d`) / `walk3d-native` при наличии 3D-примера в манифесте. Оба скрипта прошли PowerShell AST parse check.
- Без запуска Cargo-сборок проведён перенесённый прогон свежесобранных `target\debug\luxury-player.exe` и `luxury-egui-spike.exe` (2026-11-29 11:57) из каталога `%TEMP%\Luxury-relocated-Люкс-...` вне checkout с посторонним CWD и минимальным `PATH` (`System32`):
  - `luxury-player.exe --validate-project` на `collect-project` (`schema=4`) и `gltf-walk-project` (`schema=6`): **PASS**;
  - `--simulate-game` (`collect-project`: `status=won ticks=101 goals=2/2`, `restart_status=playing`): **PASS**;
  - `--simulate-game3d` (`gltf-walk-project`: `status=won ticks=76 goals=1/1 clip=Walk`): **PASS**;
  - `luxury-egui-spike.exe --headless-check` на `collect-project` (`event=editor_headless_pass edit=true undo=true dirty=false`): **PASS**;
  - `luxury-player.exe --mcp-stdio` на `cube3d-project` (`host.info` с `features=scene.read,entity.read,scene3d.read,diagnostics.read,jobs.read`): **PASS**.
- **Найденный дефект:** `luxury-egui-spike.exe --headless-check` на чисто 3D-проекте без 2D entities (`cube3d-project`) завершается с `Error: "headless check requires a 2D entity"` — нужен fallback на `scene3d.bodies` после снятия стоп-порога кэша.
- `target` не изменялся: **12,564 GiB (13 490 156 237 bytes)** (>12 GiB, сборки Cargo остановлены; release-архив `package-player.ps1` и нативные оконные прогоны не запускались).

## M8: License inventory (`THIRD_PARTY_NOTICES.md`) и `QUICKSTART.md` — 2026-11-29

- Без запуска сборок Cargo (с учётом стоп-порога `target > 12 GiB`) выполнен аудит лицензий по `Cargo.lock` (`cargo metadata --offline --locked --filter-platform x86_64-pc-windows-msvc --format-version 1`, размер `target` не менялся: 12,564 GiB / 13 490 156 237 bytes):
  - Весь Windows closure: **201** внешний crate, 0 без лицензии, 0 GPL-only/AGPL-only.
  - `luxury-player`: **173** внешних crate'а (включая `triple_buffer 9.0.1` под `MPL-2.0`); `luxury-egui-spike`: **107** (включая `epaint_default_fonts 0.35.0` под `OFL-1.1 AND Ubuntu-font-1.0` и `self_cell 1.3.0` под `Apache-2.0 OR GPL-2.0-only`); `luxury-core`: **0**.
- Созданы [THIRD_PARTY_NOTICES.md](../architecture/THIRD_PARTY_NOTICES.md) и [QUICKSTART.md](../dev/QUICKSTART.md), обновлены [README.md](../../README.md) и [QUALITY.md](./QUALITY.md).
- `./tools/check-docs.ps1` **PASS**. Открытыми по M8 остаются свежие release-архивы после обслуживания кэша, Linux-closure/CVE-scan, 30-минутный soak и независимая приёмка.

## M5/M8: ADR-021 (gamepad отложен) и полный `--workspace` `verify` — 2026-11-29

- Принят [ADR-021](../architecture/ADR.md#adr-021--отложить-gamepad-gilrs-в-10-keyboard-only--remapping-как-baseline-accepted-2026-11-29): поддержка gamepad (`gilrs`) отложена за пределы 1.0 (`не реализовано` в [ACCESSIBILITY.md](./ACCESSIBILITY.md)), базовым является keyboard-only путь с полным переназначением 9 действий и меню `Title`/`Pause`/`Settings`.
- Выполнен `./tools/build.ps1 -Action verify` на Windows (`rustc 1.99.0`, `--offline --locked`):
  - `cargo fmt --all -- --check`: **PASS**;
  - `cargo check --offline --locked --workspace --all-targets`: **PASS**;
  - `cargo clippy --offline --locked --workspace --all-targets -- -D warnings`: **PASS**;
  - `cargo test --offline --locked --workspace`: **233 passed, 0 failed** (11 `luxury-assets`, 6 `luxury-core`, 10+2 `luxury-egui-spike`, 27 `luxury-mcp`, 34+9+12+1+1+2+10+2 `luxury-player` [плюс 17 `#[ignore]` GPU-тестов, из них `hud_scaling_gpu` отдельно подтверждён на RTX 3060 DX12+Vulkan], 19 `luxury-render`, 42 `luxury-runtime`, 40+12+2+1 `luxury-scene`);
  - `cargo run --offline --locked -p luxury-headless`: **PASS** (`11 ticks`).
- **Остановка сборок по политике кэша:** после завершения `verify` размер `target` составил **12,564 GiB (13 490 155 199 bytes)**, сработал стоп-порог `12 GiB` (`build.ps1` вернул код 1 после завершения всех проверок). Дальнейшие сборки остановлены до разрешённого обслуживания локального кэша.

## M5: Title экран и полный цикл Title → Play → Pause → Settings → Title — 2026-11-29

- В [menu.rs](../../apps/player/src/menu.rs) добавлен `MenuScreen::Title` (`PLAY`, `SETTINGS`, `QUIT`), возврат из `Settings` к родителю (`Title` или `Pause`) и переход `Pause → TITLE` (`MenuEvent::ReturnToTitle`).
- В [main.rs](../../apps/player/src/main.rs) интерактивный запуск проекта (`--project` без `--smoke`) открывает `Title` в paused-состоянии до выбора `PLAY`; выход из паузы на `TITLE` перезапускает сессию в исходную точку и ставит на паузу.
- Проверено: `build.ps1 -Action fmt` PASS, `build.ps1 -Action clippy -Package luxury-player` PASS (`-D warnings`), `cargo test --offline --locked -p luxury-player --lib` **34/34 PASS** (включая `title_screen_navigates_to_settings_back_and_play_or_quit`), `hud_scaling_gpu` на **RTX 3060 DX12** и **RTX 3060 Vulkan** **PASS** (включая `Title` focus border). `target`: 11,719 GiB (12 582 961 493 bytes, предупреждение ≥8 GiB).
- Обновлены [ACCESSIBILITY.md](./ACCESSIBILITY.md) и [QUALITY.md](./QUALITY.md): открытыми по M5 остаются gamepad, screen reader, нативная интерактивная оконная приёмка и Linux.

## M5/M7: Подключение `FollowCamera3D` и `reduced_motion` в `PlaySession3D` и `luxury-player` — 2026-11-29

- В [camera3d.rs](../../crates/luxury-runtime/src/camera3d.rs) добавлены `FollowCamera3D::set_reduced_motion` и `is_reduced_motion`.
- В [play3d.rs](../../crates/luxury-runtime/src/play3d.rs) подключена презентационная follow-камера (`FollowCamera3D` со стартом точно на authored-позе и сбросом на `restart`), проброшен `reduced_motion` (`with_reduced_motion`, `set_reduced_motion`, `camera_lag`), а в [main.rs](../../apps/player/src/main.rs) настройка `self.settings.reduced_motion` применяется при старте и живом переключении из меню `Settings`.
- Проверено на Windows: `build.ps1 -Action fmt` PASS, `build.ps1 -Action test -Package luxury-runtime` **42/42 PASS**, `cargo test --offline --locked -p luxury-player --lib` **33/33 PASS** (включая `follow_camera_respects_reduced_motion_and_resets_on_restart`), `cargo test --offline --locked -p luxury-player --test runtime_cli` **10/10 PASS**, `clippy` (`luxury-runtime` и `luxury-player`, `-D warnings`) PASS. `target`: 11,719 GiB (12 582 764 254 bytes, предупреждение ≥8 GiB).
- Обновлена [ACCESSIBILITY.md](./ACCESSIBILITY.md): строка `Reduced motion` переведена в `verified CPU`; открытыми остаются `Title` экран, gamepad, нативная оконная приёмка и Linux.

## M5: GPU-проверка Pause/Settings меню и обновление ACCESSIBILITY.md — 2026-11-29

- В [hud_scaling_gpu.rs](../../apps/player/tests/hud_scaling_gpu.rs) добавлена проверка меню `Pause` и `Settings` (`build_quads_with_menu` + `MenuState`) на реальном GPU (`render_to_buffer`): подтверждены видимость рамки фокуса `FOCUS_BORDER`, смещение центроида фокуса вниз при нажатии `ArrowDown`, перенастройка громкости и биндинга `Jump → KeyK`, а также корректный рендер на `512x288` и `1280x720` при `text_scale` `1.0` и `2.0`.
- Проверено на Windows RTX 3060 (серийно `--test-threads=1`): `LUXURY_TEST_BACKEND=dx12` **PASS** (1/1) и `LUXURY_TEST_BACKEND=vulkan` **PASS** (1/1), `build.ps1 -Action fmt` PASS, `build.ps1 -Action clippy -Package luxury-player` PASS. `target`: 11,718 GiB (12 581 761 585 bytes, предупреждение ≥8 GiB).
- Обновлена матрица ограничений [ACCESSIBILITY.md](./ACCESSIBILITY.md) и [QUALITY.md](./QUALITY.md): зафиксированы verified CPU+GPU строки для меню, фокуса и ремаппинга, а также открытые границы (нативное окно/DPI на дисплее, gamepad, title screen, `reduced_motion` consumer, Linux).

## M4/M7/M5: 3D Inspector, Play/Stop toggle, Zoom и горячие клавиши в `egui-spike` — 2026-11-29

- В [examples/egui-spike/src/main.rs](../../apps/editor/src/main.rs) добавлены:
  - просмотр и выбор 3D-тел (`3D Bodies`) в Hierarchy и инспектор `Body3D` (`name`, `center`, `half_extents`, `dynamic` с блокировкой снятия флага на `character`) через `Operation::SetBody3D`, а также переключатель `3D Light` (`Operation::SetScene3D`);
  - переключатель `Play`/`Stop` (`UiAction::SetPlay`), переводящий `CommandGateway` в режим `play_active` (read-only) и обратно;
  - масштабирование интерфейса `Zoom -`/`Zoom +` (`0.75..=2.0` через `ctx.set_zoom_factor`) и клавиатурные сочетания `Ctrl+Z` (Undo), `Ctrl+Y`/`Ctrl+Shift+Z` (Redo), `Ctrl+S` (Save).
- Проверено на Windows: `build.ps1 -Action fmt` PASS, `build.ps1 -Action test -Package luxury-egui-spike` **10 unit + 2 CLI PASS** (включая `play_stop_toggle_blocks_and_restores_authoring_edits`, `keyboard_shortcuts_and_zoom_scale_drive_gateway_and_egui` и `scene3d_body_and_light_inspector_edits_commit_and_undo_through_gateway`), `build.ps1 -Action clippy -Package luxury-egui-spike` PASS (`-D warnings`). `target`: 11,717 GiB (12 581 313 074 bytes, предупреждение ≥8 GiB). Нативная оконная сборка с `egui-wgpu`/`egui-winit` остаётся открытой.

## M5: Pause/Settings меню, focus order и переназначение клавиш в `luxury-player` — 2026-11-29

- Добавлен [menu.rs](../../apps/player/src/menu.rs) (`MenuState`, `MenuScreen::Pause` / `Settings`, `MenuView`) с явным focus order (`Up`/`Down`/`Tab`/`Home`/`End`), видимым фокусом (`FOCUS_BG` + 4-сторонний `FOCUS_BORDER` + `>` маркер в [hud.rs](../../apps/player/src/hud.rs)), интерактивным изменением `Muted`, `Volume` (`AudioEngine::set_volume`), `Text Scale` (`0.75..=2.0`), `Reduced Motion`, переназначением всех 9 действий и `Reset Controls`, а также очисткой незавершённого capture и зажатых клавиш при потере фокуса.
- В [settings.rs](../../apps/player/src/settings.rs) добавлены `BindKey`, `BindAction`, `KeyBindings` (`#[serde(default)]` с обратной совместимостью для старых `settings.json`, проверкой уникальности биндингов и отказом неизвестных полей); [movement.rs](../../apps/player/src/movement.rs) и [main.rs](../../apps/player/src/main.rs) переведены на `*_with(&self.settings.bindings, ...)` с сохранением в `player.settings.json`.
- Проверено на Windows: `build.ps1 -Action fmt` PASS, `build.ps1 -Action clippy -Package luxury-player` PASS (`-D warnings`), `cargo test --offline --locked -p luxury-player --lib` **32/32 PASS** (включая `pause_and_settings_navigation_adjust_and_rebind`, `custom_bindings_remap_movement_jump_and_controls`, `menu_panel_renders_focus_highlight_and_stays_in_viewport`, roundtrip/legacy load/conflict validation в `settings.rs`) и `cargo test --offline --locked -p luxury-player --test mcp_stdio` **12/12 PASS**. `target`: 11,717 GiB (12 580 927 537 bytes, предупреждение ≥8 GiB). Нативная интерактивная оконная приёмка, gamepad, title screen и Linux остаются открытыми.

## MCP: `diagnostics.start`, `jobs.get`, `jobs.cancel` и ограниченный worker pool — 2026-11-29

- Реализован `JobManager` ([jobs.rs](../../crates/luxury-mcp/src/jobs.rs)) и подключены три read-only инструмента в [tools.rs](../../crates/luxury-mcp/src/tools/mod.rs) и [host.rs](../../crates/luxury-mcp/src/host/mod.rs): `diagnostics.start` (`checks: ["scene_integrity"]` над immutable `DiagnosticSnapshot` из `CommandGateway` с проверкой 2D parents/sprite textures/gameplay goals и 3D character/mesh bindings/camera/light/goals), `jobs.get` (постраничная выдача `Diagnostic[]` через `CursorStore` с привязкой курсора к `job_id`, только после terminal `succeeded`) и `jobs.cancel` (кооперативная отмена queued/running задач, безопасная идемпотентность на terminal states).
- В `host.info.limits` выставлены реальные квоты `active_jobs: 2`, `queued_jobs: 8` (плюс внутренние лимиты 32 retained jobs / 32 MiB retained bytes / 8 MiB per-job result / 1024 idempotency entries). В `McpHost` поле `jobs` объявляется до `gateway`, чтобы `Drop` останавливал и `join`-ил worker-потоки до освобождения `ProjectOwner` lock.
- Проверено на Windows: `build.ps1 -Action fmt` PASS, `build.ps1 -Action test -Package luxury-mcp` **27/27 PASS** (включая `diagnostics_start_pages_idempotency_and_cancel`, `QUEUE_FULL`, `IDEMPOTENCY_CONFLICT` и cooperative cancel), `build.ps1 -Action clippy -Package luxury-mcp` PASS (`-D warnings`), `cargo test --offline --locked -p luxury-player --test mcp_stdio` **12/12 PASS** (реальный subprocess stdio прогон `diagnostics.start` -> idempotent replay -> `jobs.get` paging (`limit: 1`) -> `CURSOR_EXPIRED` -> `jobs.cancel`), `cargo clippy --offline --locked -p luxury-player --test mcp_stdio -- -D warnings` PASS. `target`: 11,715 GiB (12 578 451 357 bytes, предупреждение ≥8 GiB). Обновлены [SPEC](../mcp/SPEC.md) и [QUALITY](QUALITY.md); Linux stdio/owner проверка остаётся открытой.

## M4: Redo, Create/Delete, dirty/play-lock UX в egui-spike — 2026-11-29

- В `CommandGateway` ([gateway.rs](../../crates/luxury-scene/src/gateway/mod.rs)) добавлен `redo_depth()`, а в [egui-spike](../../apps/editor/src/main.rs) (`UiModel`) расширены действия и состояния редактора: `UiAction::Create`, `UiAction::Delete`, `UiAction::Redo`, кнопка `+ New Entity`, кнопка `Delete`, индикатор `"Unsaved changes."` при `dirty()`, индикатор `"Play active (read-only)."` с отключением всех мутирующих контролов при `play_active()`, а также перенос кнопок `Undo`/`Redo`/`Save` в верхнюю панель инспектора, чтобы они оставались доступны после `Delete` и при `selected == None`.
- Проверено на Windows: `build.ps1 -Action fmt`, `-Action check -Package luxury-core`, `-Action test -Package luxury-egui-spike` (7 unit + 2 CLI PASS: добавлены тесты Redo + sync инспектора, Create→Delete→Undo→Redo, и кликов по всем заблокированным кнопкам при `play_active`), `-Action clippy -Package luxury-egui-spike` PASS, `-Action test -Package luxury-scene` (40 unit + 12 `gateway_save` + 2 `owner_lock` + 1 `owner_reparse` PASS) и `-Action clippy -Package luxury-scene` PASS. `target`: 12 565 229 593 → 12 567 188 649 bytes (11,704 GiB, предупреждение ≥8 GiB). Нативное окно с `egui-wgpu`/`egui-winit` и Linux-прогон остаются открытыми.

## M4/M8: 3D fallback, подключение `egui-wgpu`/`egui-winit 0.35.0`, очистка кэша и свежий Windows release-архив — 2026-12-07

- **Обслуживание кэша.** После проверки абсолютного пути `<repo>/target`, отсутствия активных сборок и reparse points (`Nested ReparsePoints: 0`), с явного разрешения пользователя выполнен `cargo clean`: `12,564 GiB (13 490 156 237 bytes)` → `0 bytes`.
- **M4 (`luxury-egui-spike` 3D fallback и native adapter).**
  - В [examples/egui-spike/src/main.rs](../../apps/editor/src/main.rs) исправлен `--headless-check` на чисто 3D-проектах без 2D entities (fallback на `scene3d.bodies` через `UiAction::SetBody3D` + Undo-проверка), заблокирована кнопка `+ New Entity` на 3D-сценах (`has_scene3d`) чтобы не смешивать 2D/3D, добавлен тест `relocated_3d_project_survives_two_editor_processes_without_scene_writes` в [headless_cli.rs](../../apps/editor/src/tests.rs) (`samples/cube3d-project`).
  - Подключены `egui-wgpu =0.35.0` (`default-features=false`) и `egui-winit =0.35.0` (`default-features=false`, `bytemuck`/`x11`/`wayland`), `Cargo.lock` обновлён офлайн (`358` записей, единые `egui 0.35.0`, `wgpu 29.0.4`, `winit 0.30.13`, лицензии добавленных пакетов `MIT OR Apache-2.0`).
  - Добавлен [gpu.rs](../../apps/editor/src/gpu.rs) (`EguiOverlayRenderer` с очередью `pending_textures`, чтобы пропущенные swapchain-кадры не теряли font atlas — первый GPU-прогон поймал реальный пропуск `TextureId::Managed(0)` при отброшенном delta первого кадра) и [window.rs](../../apps/editor/src/window/mod.rs) (нативное окно `--project <root> [--backend auto|dx12|vulkan] [--smoke]` через `Renderer::render_with_overlay`, `ProjectOwner` + `CommandGateway` + живой `RuntimeRunner` для Play-режима).
  - Offscreen GPU-тест `egui_wgpu_renders_editor_panels_over_clear_viewport_offscreen` на **RTX 3060 DX12** (`0.75 s`) и **Vulkan** (`0.37 s`) подтвердил отрисовку левой/правой панелей egui, сохранение clear-цвета в центральном viewport и обновление GPU-пикселей после `Zoom +`.
- **Workspace `verify`.** `./tools/build.ps1 -Action verify` **PASS**: `fmt`, `check --all-targets`, `clippy -D warnings`, **247 passed / 0 failed / 25 ignored**, `luxury-headless` (`11 ticks`). `target` после `verify`: `3,300 GiB (3 543 094 009 bytes)`.
- **M8 свежий Windows release-архив, soak и release baseline.**
  - В [test-package.ps1](../../tools/test-package.ps1) исправлена проверка `walk3d` (`goals=1/1` / `restart_goals=0/1` вместо ошибочного `2/2`, найденного первым реальным прогоном `test-archive.ps1 -RequireWalk3D`).
  - Собран свежий Windows release-пакет `dist/dev-a2c294e3858c44a3adb3efb5a892a7d2.zip` (`18 135 664` bytes, SHA-256 `881f29bdc7e6dd88197291ee4ba1fe11267d943f03a0874cfffcd84d6152ff81`; `luxury-player.exe` `12 928 512` bytes, SHA-256 `40661683e2cfae662f93ef4302e5570faa022810d6a05393859306b7ceb4c137`; `luxury_player.pdb` `44 199 936` bytes; `Cargo.lock` SHA-256 `3e2e9a74e03a9f03610d5f6e5398e7bcffe8ce00a925ee7dfc53a8b84a20b750`).
  - `./tools/test-archive.ps1 -RequireCollect -RequireWalk3D`: **PASS** (`help`, `collect`, `walk3d`, и 3 негативных отказа: `Hash mismatch`, отсутствующий `checker.png`, отсутствующий `walk.gltf`).
  - `./tools/soak-headless.ps1 -Cycles 20 -IncludeWalk3D`: **PASS** (20 циклов Collect + 20 циклов Walk3D, хеши файлов не изменились).
  - 3-кратный **release** baseline (Windows x64, без окна): `--simulate-game` медиана **201,76 ms** `[185,48; 201,76; 246,80]`, Peak RSS **6,18 MiB**; `--simulate-game3d` медиана **186,55 ms** `[185,21; 186,55; 222,54]`, Peak RSS **5,08 MiB**.
  - `cargo metadata` Windows closure: **205** внешних crate'ов (`luxury-player`: `173`, `luxury-egui-spike`: `168`), `0` без лицензии, `0` GPL-only. `target`: **4,529 GiB (4 862 709 215 bytes)** (ниже warning 8 GiB и stop 12 GiB).
- **Не проверялось:** живое интерактивное окно `luxury-egui-spike --project ... [--smoke]`, 15-минутное прохождение в окне `luxury-player` (2D/3D) с живым аудио, Linux-стенд и CVE scan.

## M4/Render/Scope: Windows-only 1.0 ([ADR-022](../architecture/ADR.md)), живой skill проекта, 3D-viewport редактора и приоритет Vulkan — 2026-12-07

- **Платформенный контракт ([ADR-022](../architecture/ADR.md)).** По прямому решению пользователя Linux исключён из обязательных целей 1.0: целевая платформа — **Windows x64** (`Vulkan` и `DX12`). Обновлены [README](../../README.md), [ROADMAP](ROADMAP.md), [QUALITY](QUALITY.md) и [AGENTS](../../AGENTS.md).
- **Живой skill проекта.** Создан [`.agents/skills/luxury-engine/SKILL.md`](../../.agents/skills/luxury-engine/SKILL.md) как единый актуальный справочник по всем 9 крейтам, схемам `1..=6`, инвариантам, сборке/упаковке и тестам; в [AGENTS.md](../../AGENTS.md) закреплено правило читать и обновлять его на каждом запросе.
- **Приоритет Vulkan над DX12.** В [luxury-render](../../crates/luxury-render/src/lib.rs) добавлены `backend_candidates` (при `auto` всегда пробуется `Backends::VULKAN`, затем fallback на `Backends::DX12`; явные `vulkan`/`dx12` не подменяются), `create_offscreen_device` и явный перебор кандидатов в `Renderer::new`. Единичный порядок подтверждён unit-тестом `backend_candidates_prioritize_vulkan_over_dx12` и реальным GPU-тестом `auto_backend_prefers_vulkan_and_supports_explicit_dx12` (`0.63 s`: `auto` → `Vulkan`, `DX12` → `Dx12` на RTX 3060).
- **3D-viewport в редакторе.** В `luxury-render` добавлены `Renderer::render_3d_with_overlay` и [offscreen::render_to_buffer_with_overlay](../../crates/luxury-render/src/offscreen.rs); в [window.rs](../../apps/editor/src/window/mod.rs) добавлена `build_3d_editor_scene` (`World3D` + `scene3d_quads_clipped` + `Play3DState`), чтобы `luxury-egui-spike --project` отображал 3D-сцены вместе с `egui`-панелями и в Play-режиме; в [gpu.rs](../../apps/editor/src/gpu.rs) добавлен offscreen GPU-тест `egui_wgpu_renders_3d_scene_and_editor_panels_offscreen`.
- **Проверки:** `./tools/build.ps1 -Action verify` **PASS** (`fmt`, `check --all-targets`, `clippy -D warnings`, **249 passed / 0 failed / 27 ignored**, `luxury-headless` 11 ticks); `auto_backend_prefers_vulkan_and_supports_explicit_dx12` **PASS**; оба `egui_wgpu_renders_*` GPU-теста (2D и 3D) **PASS** на **Vulkan** (`0.41 s`) и **DX12** (`0.90 s`). `target`: **4,837 GiB (5 194 069 430 bytes)**.
- **Не проверялось:** живое интерактивное окно (`luxury-egui-spike --project ... [--smoke]` / 15-мин прогон `luxury-player`), рендер glTF-мешей (в отличие от projected AABB-боксов) внутри editor viewport и CVE scan.

## M4/M7/Scope: 3D-only 1.0 ([ADR-023](../architecture/ADR.md)), общий `luxury_runtime::scene3d_meshes` и 3D glTF+PBR+shadow viewport редактора — 2026-12-07

- **Продуктовый контракт ([ADR-023](../architecture/ADR.md)).** По прямому решению владельца 1.0 сфокусирован как **3D-движок** под **Windows x64** (`Vulkan > DX12`, [ADR-022](../architecture/ADR.md)); отдельная 2D-игра (M3) переведена в post-1.0 / non-gating статус при сохранении существующего 2D-кода и тестов. Обновлены [ADR](../architecture/ADR.md), [AGENTS](../../AGENTS.md), [README](../../README.md), [ARCHITECTURE](../architecture/ARCHITECTURE.md), [ROADMAP](ROADMAP.md), [QUALITY](QUALITY.md), [EXECUTION_PLAN](EXECUTION_PLAN.md) и [living skill](../../.agents/skills/luxury-engine/SKILL.md).
- **Общий 3D-экстрактор кадров (`luxury-runtime`).** Модуль `scene3d_meshes` перенесён из `apps/player/src/scene3d_meshes.rs` в [crates/luxury-runtime/src/scene3d_meshes.rs](../../crates/luxury-runtime/src/scene3d_meshes/mod.rs) (`luxury-runtime` получил прямую зависимость от `luxury-render`, а `luxury-player` реэкспортирует `pub use luxury_runtime::scene3d_meshes;` без дублирования).
- **Полный 3D glTF + PBR + directional shadow viewport в редакторе ([window.rs](../../apps/editor/src/window/mod.rs), [gpu.rs](../../apps/editor/src/gpu.rs)).** В `luxury-egui-spike` прежний box-only `build_3d_editor_scene` заменён на `EditorFrame3D` + `build_3d_editor_frame(&world, gateway.models(), aspect)`: редактор строит и рисует как depth-tested AABB-боксы/триггеры, так и привязанные glTF-меши, PBR-освещение и directional shadow через `Renderer::render_3d_with_overlay` (и `render_to_buffer_with_overlay` в offscreen-тестах).
- **Проверки:**
  - `./tools/build.ps1 -Action verify`: **PASS** (`cargo fmt --check`, `cargo check --all-targets`, `cargo clippy --all-targets -- -D warnings`, **249 passed / 0 failed / 28 ignored**, `luxury-headless` 11 ticks); `target` после `verify`: `5,306 GiB (5 697 006 735 bytes)`.
  - Offscreen GPU (`--ignored --test-threads=1`) на **RTX 3060**:
    - **Vulkan:** `auto_backend_prefers_vulkan_and_supports_explicit_dx12` **PASS** (`0.53 s`); `luxury-egui-spike` **3/3 PASS** (`0.65 s`: clear viewport, 3D AABB `cube3d-project`, и новый `egui_wgpu_renders_3d_gltf_and_shadow_with_editor_panels_offscreen` на `gltf-walk-project`).
    - **DX12:** `auto_backend_prefers_vulkan_and_supports_explicit_dx12` **PASS** (`0.51 s`); `luxury-egui-spike` **3/3 PASS** (`1.68 s`).
  - Итоговый `target` после проверок (`./tools/build.ps1 -Action report`): **5,382 GiB (5 779 345 081 bytes)** (в пределах политики `< 8 GiB` warning / `< 12 GiB` stop).
- **Не проверялось на этом срезе:** живое интерактивное окно `luxury-egui-spike --project samples/gltf-walk-project [--smoke]` и `luxury-player`, пересборка Windows release ZIP на изменённом коде, реальное аудиоустройство и CVE scan.

## M4/M7/M8: `PlaySession3D` в `luxury-runtime`, ввод 3D Play в редакторе, live-window `--smoke` и свежий Windows ZIP — 2026-12-07

- **Общая 3D Play-сессия (`luxury-runtime::play3d`).** Модуль [play3d.rs](../../crates/luxury-runtime/src/play3d.rs) (`PlaySession3D`, `PlayFrame3D`, `STEP`, `MAX_FRAME`) перенесён из `apps/player` в `luxury-runtime` с реэкспортом `pub use luxury_runtime::play3d;` в [apps/player/src/lib.rs](../../apps/player/src/lib.rs).
- **3D Play-режим в редакторе ([window.rs](../../apps/editor/src/window/mod.rs)).** Устаревший box-only `Play3DState` заменён на `PlaySession3D` + `EditorPlayKeys` (`WASD`/стрелки + non-repeat `Space` jump edge + `R` restart + сброс на `Focused(false)`), что даёт в Play-режиме редактора ту же анимацию (`Locomotion` walk/idle), поворот (`FacingYaw`), `FollowCamera3D` и directional shadow, что и в standalone. Добавлен unit-тест `play_3d_session_in_editor_drives_gltf_locomotion_and_reset`.
- **Проверки кода и GPU (RTX 3060):**
  - `./tools/build.ps1 -Action verify`: **PASS** (`fmt`, `check --all-targets`, `clippy -D warnings`, **250 passed / 0 failed / 28 ignored**, `luxury-headless` 11 ticks).
  - Offscreen GPU (`--ignored --test-threads=1`): **Vulkan** (`auto_backend_prefers_vulkan_and_supports_explicit_dx12` `0.56 s`, `luxury-egui-spike` **3/3** `0.58 s`, `scene3d_mesh_playable_gpu` **10/10** `2.96 s`) и **DX12** (`auto_backend_prefers_vulkan_and_supports_explicit_dx12` `0.53 s`, `luxury-egui-spike` **3/3** `1.48 s`, `scene3d_mesh_playable_gpu` **10/10** `6.59 s`).
- **Свежий Windows release ZIP и live-window `--smoke` (`RTX 3060`, NVIDIA `621.47`):**
  - Собран и проверен пакет `dist/dev-b16c2619fe9641bba7ae4cce26f19052.zip` (`18 136 410` bytes, SHA-256 `d9236efd94b3ee2bac19211ef1bcb39136550c074b5520ae1086d037a5a46032`; `luxury-player.exe` `12 924 928` bytes, SHA-256 `c121bc59f70f4351953efe9e16c666fe6fcfb955d12f0e644b08ec476d2acd50`; `luxury_player.pdb` `44 167 168` bytes; `Cargo.lock` SHA-256 `2027c7463a70a8590f002fbba494cf6cc5ad8419a5ffd3a5e163443093fbaed6`).
  - `./tools/test-archive.ps1 -RequireCollect -RequireWalk3D`: **PASS** (включая Unicode-папку `Luxury package Люкс ...` и 3 негативных отказа).
  - `./tools/soak-headless.ps1 -Cycles 20 -IncludeWalk3D`: **PASS**.
  - 3-run release `--simulate-game3d` (`gltf-walk-project`): `[200.79; 207.19; 249.36] ms` (медиана **207,19 ms**), Peak RSS `8,17–8,88 MiB`.
  - **Живое окно `--smoke`** на `samples/gltf-walk-project`: упакованный `luxury-player.exe --smoke` **PASS** на **Vulkan**, **DX12** и **`auto`** (`auto` выбрал **Vulkan**, exit `0`, `frames=8`, `resize=800x450`, `zero_size_guard=true`); `luxury-egui-spike.exe --smoke` **PASS** на **Vulkan**, **DX12** и **`auto`** (`auto` выбрал **Vulkan**, exit `0`, `mode=3d`, `editor_smoke_pass frames=8`).
  - `target`: **5,640 GiB (6 055 825 478 bytes)** (`< 8 GiB` warning / `< 12 GiB` stop).
- **Не проверялось:** длительная (15–30 мин) интерактивная сессия в окне с реальным аудиоустройством, live 60 FPS frame-time замерение, promotion `examples/egui-spike` → `apps/editor` и CVE scan.

## M7/M8/QA: Автоматизированный 3D тест-сьют с видеозаписью (`.avi`) и статистикой `avg` / `1% low` / `max` — 2026-12-07

- **Статистика кадров (`luxury-core::stats`).** В [stats.rs](../../crates/luxury-core/src/stats.rs) (`std`-only) реализован `FrameStats`: расчёт `avg`, `min`, `max`, `p50`, `p95`, `p99`, `1% low` (`worst_1pct_ms` / `fps_1pct_low`), `0.1% low`, `stddev` и детерминированный JSON-вывод (4 unit-теста в `luxury-core`).
- **Видеозахват без внешних кодеков (`luxury-render::capture`).** В [capture.rs](../../crates/luxury-render/src/capture.rs) (`unsafe_code = "forbid"`) реализован `AviWriter` — потоковая запись стандартных RIFF/AVI Uncompressed 24-bit BGR (`DIB `) видеофайлов с `idx1` индексом и ограничением 1.5 GiB (2 unit-теста). Запись видео выполняется после замера `cpu_ns`/`gpu_ns`, чтобы дисковый I/O не искажал статистику кадра.
- **12 GPU 3D-сценариев + стресс + инструмент запуска ([suite3d_gpu.rs](../../apps/player/tests/suite3d_gpu.rs), [run-3d-suite.ps1](../../tools/run-3d-suite.ps1)).**
  - Покрыты: `s01` полный проход Walk3D + Goal + Restart, `s02` Hazard loss + freeze + recovery, `s03` прыжок/гравитация/wall-slide, `s04` сдвиг directional shadow, `s05a/b` `FollowCamera3D` vs `reduced_motion`, `s06` skinned `Idle↔Walk` blend, `s07` PBR vs headlight fallback, `s08` near-plane clipping + backfaces, `s09` 5×7 HUD поверх `Depth::Test`, `s10` стресс 46 glTF-мешей (120 кадров, `640×360`), `s11` HD `1280×720` бенчмарк, `s12a/b` пиксельный детерминизм + 2 CPU регрессионных/стресс-теста (`1000` тиков + pipeline smoke).
  - Прогон `./tools/run-3d-suite.ps1 -Backend both -IncludeExtraGpuSuites` на **RTX 3060**: **2/2** CPU + **12/12** `suite3d_gpu` + **10/10** `scene3d_mesh_playable_gpu` + **3/3** `luxury-egui-spike` **PASS** как на **Vulkan**, так и на **DX12**.
  - Сгенерированы **28 `.avi` видео**, JSON-телеметрия, `captures/suite3d-20261207-080946/report.md` (исторический артефакт удалён) и интерактивный HTML-дашборд в `captures/suite3d-20261207-080946/` (`1,092 GiB`, 1 172 133 080 bytes отдельно от `target`).
  - Ключевые steady-state замеры (offscreen + GPU readback, debug build): `s11_hd_1280x720_walk3d` — **Vulkan `22,76 ms` (`43,9 FPS` avg, `37,8 FPS` 1% low, max all `43,96 ms`)** против **DX12 `31,24 ms` (`32,0 FPS` avg, `23,5 FPS` 1% low, max all `74,37 ms`)**; CPU-часть по всем обычным сценам `0,08–0,18 ms`; стресс `s10` (46 мешей в текущем per-frame transient `MeshBatch` без кэша пайплайнов) показал `337,80 ms` (`3,0 FPS`) на Vulkan / `354,38 ms` (`2,8 FPS`) на DX12 — точный профиль для будущего кэширования/инстансинга батчей.
- **`./tools/build.ps1 -Action verify`:** **PASS** (`258` passed / `0` failed / `40` ignored), `target`: **5,717 GiB (6 138 059 467 bytes)**.

## M7/M8/Render: Специализированный 3D-полигон (`samples/polygon3d-project`) и общий `MeshBatch` — 2026-12-07

- **Чистый 3D-полигон без 2D-элементов ([generate_polygon3d.py](../../tools/generate_polygon3d.py), `samples/polygon3d-project`).**
  - Детерминированно сгенерированы **7 PBR glTF 2.0 моделей** с **7 процедурными sRGB PNG-текстурами** (`floor_concrete.png` 512×512; `barrier_hazard.png`, `pillar_chrome.png`, `platform_grid.png`, `beacon_gold.png`, `hazard_core.png`, `bot_armor.png` 256×256):
    - `arena_tile.gltf` (9 плит пола 36×36 м, `roughness: 0.86`, `metallic: 0.08`),
    - `wall_barrier.gltf` (7 барьеров скольжения с жёлто-чёрной разметкой),
    - `pillar_chrome.gltf` (8 24-гранных гладких хромированных колонн, `metallic: 0.92`, `roughness: 0.18`),
    - `step_platform.gltf` (6 паркур-платформ 0.90 м под `JUMP_SPEED = 5.0`),
    - `beacon_goal.gltf` (2 золотых кристалла цели, `metallic: 0.95`, `roughness: 0.14`),
    - `hazard_core.gltf` (2 3D-реактора опасности),
    - `bot_character.gltf` (6-костный skinned 3D-робот с циановым визором и циклом анимации `Walk` 0.8 с).
  - Сцена `main.scene.json` (schema 6): **0** 2D entities, **35** 3D-тел (все 35 привязаны к текстурированным glTF-мешам, без голых боксов на телах) + 4 триггера (`GoalAlpha`, `GoalBeta`, `HazardWest`, `HazardNorthWest`), валидатор генератора проверяет отсутствие попарных AABB-пересечений.
- **Ускорение рендера `MeshBatch` в 5.5–6.0× ([mesh/mod.rs](../../crates/luxury-render/src/mesh/mod.rs), [offscreen.rs](../../crates/luxury-render/src/offscreen.rs)).** Вынесен общий shader/pipeline/sampler/lighting pass (`MeshBatch::new_many` + `MeshDrawGpu`) вместо перекомпиляции `mesh.wgsl` и создания `RenderPipeline` на каждый меш в кадре. На `p01` (35 мешей, 1280×720) время кадра Vulkan сократилось с `293,53 ms (3,4 FPS)` до **`53,71 ms (18,6 FPS)`**, на `p05` (58 мешей) — с `491,96 ms (2,0 FPS)` до **`82,66 ms (12,1 FPS)`** (debug build + GPU readback).
- **Тесты и видео полигона ([polygon3d_gpu.rs](../../apps/player/tests/polygon3d_gpu.rs), [run-3d-suite.ps1](../../tools/run-3d-suite.ps1) `-PolygonOnly`):**
  - CPU (`verify`): `cpu_polygon3d_project_is_pure_3d_owns_gateway_and_completes_two_goal_route` **PASS** (чистый 3D-проект, `ProjectOwner` + `CommandGateway::SetScene3D` + Undo, полный двухцелевой маршрут + restart).
  - Живые окна `--smoke` на `samples/polygon3d-project`: `luxury-player.exe --smoke` (`meshes=35`, `Vulkan RTX 3060`, `frames=8`, `resize=800x450`, `zero_size_guard=true`) и `luxury-egui-spike.exe --smoke` (`mode=3d`, `editor_smoke_pass frames=8`) — **PASS**.
  - Прогон `./tools/run-3d-suite.ps1 -Backend both -PolygonOnly` → `captures/polygon3d-20261207-082705/report.md` (`1,452 GiB`, 10 `.avi` видео + `report.html`; позднее заменён прогоном `suite3d-20261207-084041`): **5/5 PASS** на **Vulkan** и **5/5 PASS** на **DX12**:
    - `p01` HD 1280×720 (35 мешей, 8802 вершин, 150 кадров): Vulkan **`18,6 FPS` avg / `14,4 FPS` 1% low / `71,58 ms` max** vs DX12 `12,2 FPS` avg / `9,1 FPS` 1% low / `193,55 ms` max.
    - `p05` Stress 800×450 (58 мешей, 17 766 вершин, 120 кадров): Vulkan **`12,1 FPS` avg / `9,4 FPS` 1% low / `107,15 ms` max** vs DX12 `8,8 FPS` avg / `6,7 FPS` 1% low / `164,11 ms` max.
- **Итоговый диск:** `target`: **5,792 GiB (6 219 281 429 bytes)**; отдельно `captures/` (`suite3d` + `polygon3d`): ~`2,544 GiB`.

## M3/M7/MT: Многопоточный `JobPool` на все ядра и полноценная 3D-физика в `World3D` — 2026-12-07

- **Многопоточное ядро (`luxury-core::jobs::JobPool`).** В [jobs.rs](../../crates/luxury-core/src/jobs.rs) реализован персистентный lock-free chunk-stealing пул (`AtomicUsize` + `Condvar`, вызывающий поток участвует как lane 0, `IN_POOL_WORKER` защищает вложенные вызовы от deadlock, panic propagation, `std`-only, 0 `unsafe`), автоматически масштабируемый по `std::thread::available_parallelism()` (`12` логических ядер на тестовом хосте):
  - `luxury_scene::load_project` ([lib.rs](../../crates/luxury-scene/src/lib.rs)): параллельный glTF/PNG импорт через `parallel_scope_map`.
  - `luxury_runtime::scene3d_meshes::build_frames` ([scene3d_meshes.rs](../../crates/luxury-runtime/src/scene3d_meshes/mod.rs)): параллельная подготовка мешей (трансформации, skinning, нормали, текстуры) по телам с детерминированным порядком.
- **3D-физика, динамические ящики и 3D-запросы ([world3d.rs](../../crates/luxury-runtime/src/world3d/mod.rs)).**
  - Для `Body3D` добавлены линейная скорость `velocity`, `grounded`, `friction`, `restitution`, API `set_body_velocity` / `apply_impulse` / `body_velocity`, полный сброс в `restart_game()`.
  - Все `dynamic: true` тела симулируются с гравитацией `g`, отскоком (`restitution`), поверхностным трением, столкновениями dynamic↔static и dynamic↔dynamic (включая штабелирование и толкание 3D-ящиков персонажем вдоль X/Z без проникновения в стены) с многопоточным broadphase/sweep и детерминированным single-owner commit по `Uuid`.
  - Добавлены 3D `World3D::raycast` (closest hit с точкой, дистанцией и точной нормалью грани `normal`) и `World3D::query_aabb` (с поддержкой многопоточного прохода на плотных сценах).
- **Обновление 3D-полигона (`samples/polygon3d-project`) и GPU-видео-сьют ([generate_polygon3d.py](../../tools/generate_polygon3d.py), [polygon3d_gpu.rs](../../apps/player/tests/polygon3d_gpu.rs)).**
  - Добавлен текстурированный PBR cargo crate (`crate_physics.gltf` + `crate_physics.png` 256×256) и **3 динамических тела** (`PhysicsCrate_1..3` — толкаемый по полу ящик, падающий с 3.2 м под гравитацией ящик и ящик на ступени `StepPlatform_5`); сцена расширена до **38** 3D-тел / **8** glTF-моделей.
  - Новый CPU-тест `cpu_polygon3d_physics_push_gravity_and_raycast_with_multicore_verify` и GPU/AVI сценарий `p06_polygon3d_dynamic_crates_physics_and_raycast` (`800×450`, 90 кадров).
- **Проверено локально (`RTX 3060`, NVIDIA `621.47`, 12 CPU threads):**
  - `./tools/build.ps1 -Action verify`: **PASS** (`fmt --check`, `check --workspace --all-targets`, `clippy -D warnings`, **268 passed / 0 failed / 46 ignored**, `luxury-headless` 11 ticks).
  - Живые окна `--smoke` на обновлённом `samples/polygon3d-project`: `luxury-player.exe --smoke --backend vulkan` (`meshes=38`, `frames=8`, `resize=800x450`) и `luxury-egui-spike.exe --smoke --backend vulkan` (`mode=3d`, `frames=8`) — **PASS**.
  - `./tools/run-3d-suite.ps1 -Backend both -PolygonOnly` → `captures/suite3d-20261207-084041/report.md` (исторический артефакт удалён) (`1,634 GiB`, 12 `.avi` видео `p01`–`p06` + `report.html`): **6/6 PASS** на **Vulkan** и **6/6 PASS** на **DX12**:
    - `p01` HD 1280×720 (`38` мешей, 150 кадров): Vulkan **`50,62 ms` (`19,8 FPS` avg, `12,9 FPS` 1% low, `106,11 ms` max all, CPU avg `5,05 ms`)** vs DX12 `83,65 ms` (`12,0 FPS` avg, `8,7 FPS` 1% low, `204,39 ms` max all).
    - `p05` Stress 800×450 (`61` меш, 18 522 вершин, 120 кадров): Vulkan **`72,32 ms` (`13,8 FPS` avg, `10,9 FPS` 1% low, `92,90 ms` max all)** vs DX12 `116,02 ms` (`8,6 FPS` avg, `7,1 FPS` 1% low, `163,26 ms` max all).
    - `p06` Dynamic 3D Physics & Raycast 800×450 (`38` мешей, 90 кадров): Vulkan **`51,09 ms` (`19,6 FPS` avg, `13,1 FPS` 1% low, `76,42 ms` max all)** vs DX12 `77,69 ms` (`12,9 FPS` avg, `10,9 FPS` 1% low, `146,69 ms` max all).
  - Устаревший дубликат `captures/polygon3d-20261207-082705` удалён; в `captures/` остались актуальные `suite3d-20261207-080946` (`1,092 GiB`) и `suite3d-20261207-084041` (`1,634 GiB`).

## Render Performance & Visual Quality (Этап 1 + Этап 2) — 2026-12-07

- **Этап 1 (Производительность без потери качества):**
  - Реализован резидентный GPU-кэш [`GpuRenderCache`](../../crates/luxury-render/src/cache/mod.rs) (переиспользование скомпилированных WGSL-шейдеров, bind group layouts, samplers, pipelines, загруженных текстур по `texture_id`, статических VBO/IBO по `geometry_id`, общих dynamic/instance/uniform-буферов и render targets) для оконного `Renderer` и многокадрового [`OffscreenRenderer`](../../crates/luxury-render/src/offscreen.rs).
  - В [`luxury-runtime::scene3d_meshes`](../../crates/luxury-runtime/src/scene3d_meshes/mod.rs) и [`play3d`](../../crates/luxury-runtime/src/play3d.rs) добавлены `ModelRenderCache` и `MeshInstance`: статические/ригидные меши держат локальные вершины/текстуры в `Arc` без per-frame клонирования и пересборки на CPU, передавая на GPU только 4×4 `model_matrix` + 3×3 `normal_matrix` с GPU instancing по `(geometry_id, texture_id)` (в [mesh.wgsl](../../crates/luxury-render/src/mesh.wgsl) и [shadow.wgsl](../../crates/luxury-render/src/shadow.wgsl)); для skinned-мешей (`TestBot`) сохранён корректный путь деформации по костям.
  - В [Renderer](../../crates/luxury-render/src/lib.rs) добавлен `PresentModePreference` (`Fifo` по умолчанию, `Mailbox`, `Immediate`) и `Renderer::set_present_mode`; в [apps/player](../../apps/player/src/main.rs) добавлены `--present-mode`, `--msaa 1|4`, `--benchmark-frames` и убран двойной 16ms sleep поверх VSync.
- **Этап 2 (Чёткость графики):**
  - **HiDPI:** `apps/player` и `examples/egui-spike` используют `LogicalSize(1280, 720)` и обновляют физический swapchain при `ScaleFactorChanged`.
  - **Mipmaps + Анизотропия + Текстуры:** однократная генерация sRGB-цепочки mipmap-уровней в линейном свете + трилинейный сэмплер с `anisotropy_clamp: 16`; текстуры полигона в [generate_polygon3d.py](../../tools/generate_polygon3d.py) повышены до `1024×1024` (`floor_concrete.png`) и `512×512` (остальные 7 текстур).
  - **4× MSAA:** добавлен `MsaaSamples` (`X1`/`X4`, `4×` по умолчанию в `Renderer` и в сьютах `polygon3d_gpu`/`suite3d_gpu`) с resolve 3D mesh/depth-прохода до HUD/overlay и offscreen readback.
  - **Тени:** `fit_instance_shadow`/`fit_mesh_shadow` повышены с `512` до `2048`, сэмплер переведён на `Linear` comparison, в `mesh.wgsl` добавлены 3×3 (9-tap) PCF и slope-scaled + normal offset bias.
- **Сравнительные замеры (`RTX 3060`, `samples/polygon3d-project`):**
  - **Offscreen `polygon3d_gpu` (`p01` 720p 38 мешей / `p05` 450p 61 меш):**
    - Vulkan `p01`: **ДО** `51.66 ms` (`19.4 FPS` avg, `15.3` 1% low; CPU `4.89`, GPU render `45.22`, readback `1.68`) → **Этап 1** `7.69 ms` (`130.0 FPS` avg, `93.0` 1% low) → **Этап 2 (4× MSAA + PCF 2048 + mipmaps)** `8.27 ms` (`121.0 FPS` avg, `87.9` 1% low; `p95=9.12 ms`, `p99=11.12 ms`).
    - Vulkan `p05`: **ДО** `75.15 ms` (`13.3 FPS`) → **Этап 1** `8.81 ms` (`113.5 FPS`) → **Этап 2** `9.16 ms` (`109.2 FPS` avg, `81.1` 1% low).
    - DX12 `p01`: **ДО** `79.36 ms` (`12.6 FPS`) → **Этап 1** `9.75 ms` (`102.6 FPS`) → **Этап 2** `10.13 ms` (`98.7 FPS` avg, `74.5` 1% low).
    - DX12 `p05`: **ДО** `112.59 ms` (`8.9 FPS`) → **Этап 1** `10.46 ms` (`95.6 FPS`) → **Этап 2** `11.18 ms` (`89.5 FPS` avg, `66.2` 1% low).
  - **Live `--release` (`luxury-player`, без readback-оверхеда):**
    - Vulkan: **ДО (`Fifo` 960×540)** `11.38 ms` (`87.9 FPS` avg, `71.1` 1% low) → **Этап 1 (`Fifo`)** `0.78 ms` (`1280.8 FPS`) / (`Immediate`) `0.86 ms` (`1161.5 FPS`) → **Этап 2 (1280×720, `4×` MSAA, `Fifo`)** `0.89 ms` (`1125.6 FPS` avg, `578.1` 1% low) / (`Immediate`) `0.83 ms` (`1209.8 FPS` avg, `768.8` 1% low).
    - DX12: **ДО (`Fifo` 960×540)** `15.00 ms` (`66.7 FPS` avg, `45.2` 1% low) → **Этап 1 (`Fifo`)** `1.08 ms` (`927.8 FPS`) / (`Immediate`) `1.10 ms` (`906.0 FPS`) → **Этап 2 (1280×720, `4×` MSAA, `Fifo`)** `1.48 ms` (`677.9 FPS` avg, `355.4` 1% low) / (`Immediate`) `1.15 ms` (`871.1 FPS` avg, `500.3` 1% low).
- **Проверки:** `./tools/build.ps1 -Action verify` **PASS**; `./tools/run-3d-suite.ps1 -Backend both -PolygonOnly` → `captures/suite3d-20261207-085859/report.md` (исторический артефакт удалён) **6/6 PASS** на Vulkan и DX12; `luxury-render` **5/5**, `directional_shadow_gpu` **1/1**, `gltf_mesh_gpu` **2/2**, `scene3d_mesh_playable_gpu` **10/10**, `hud_scaling_gpu` **1/1**, `suite3d_gpu` **12/12**, `luxury-egui-spike` **3/3** — все **PASS** на Vulkan и DX12; `--release --smoke` PASS на Vulkan и DX12. `target`: `7.093 GiB` (`7 615 603 894` bytes).

## 3D Engine Stages 1–4 (Async Assets, PBR+CSM+SSAO+Bloom, `apps/editor` & Spatial Audio) — 2026-12-07

- **Этап 1 (Производительность 2.0 & Многопоточность):**
  - Параллельная генерация LUT sRGB mipmap-уровней (`JobPool`), явный `warmup_3d` (снятие пика старта на последующих кадрах).
  - Потоковый загрузчик ассетов ([asset_stream.rs](../../crates/luxury-runtime/src/asset_stream.rs): `AssetStreamQueue`, `AssetLoadState`) + дозированная GPU-загрузка с byte budget и `1×1` placeholder.
  - Параллельный Frustum Culling (`FrustumPlanes`), расширенный бюджет 3D-сцены (`1024` draw calls), **GPU Skinning** (`64`-костная uniform-палитра в [mesh.wgsl](../../crates/luxury-render/src/mesh.wgsl)) и pipelining подготовки 3D-кадра в фоновом потоке (`PlaySession3D::spawn_frame`).
- **Этап 2 (Визуальное качество AAA):**
  - 2-каскадные texel-snapped CSM-тени ([shadow.wgsl](../../crates/luxury-render/src/shadow.wgsl), `fit_instance_shadow_cascades`), полный PBR (`TANGENT`, normal/metallic-roughness/AO/emissive maps + `generate_linear_mipmaps`, [generate_polygon3d.py](../../tools/generate_polygon3d.py)), процедурный Skybox ([skybox.wgsl](../../crates/luxury-render/src/skybox.wgsl)) + hemisphere/GGX IBL, 1× depth prepass → SSAO ([ssao.wgsl](../../crates/luxury-render/src/ssao.wgsl)), HDR `Rgba16Float` + Bloom + ACES Filmic ([post.wgsl](../../crates/luxury-render/src/post.wgsl)) и до `MAX_LOCAL_LIGHTS = 16` локальных источников света (`PointLight`/`SpotLight`).
- **Этап 3 (Cooked Cache, `apps/editor` & Shared Write-MCP):**
  - Контент-адресуемый бинарный кэш ассетов [cook.rs](../../crates/luxury-scene/src/cook.rs) (`LUXCOOK1` v2 + SHA-256 + `cap-std` reparse-free I/O + откат при порче) и CLI `--cook-cache` в `luxury-player` (`samples/polygon3d-project`: `8` моделей, `22 924 007` bytes, повторный прогон `up_to_date=8`).
  - Promotion `examples/egui-spike` → [apps/editor](../../apps/editor/Cargo.toml) (`luxury-editor.exe`, модульное разбиение `main.rs`, `ui.rs`, `picking3d.rs`, `gpu.rs`, `window.rs`, `tests.rs`) с 3D raycast picking, X/Y/Z axis gizmos (`screen_ray`, `pick_gizmo_axis`, `axis_line_parameter`), кнопкой `Cook Cache` и shared write-MCP over `--mcp-stdio` (`--mcp-allow-write`, `--mcp-allow-delete`, `--mcp-allow-save`).
  - В [crates/luxury-mcp/src/stdio.rs](../../crates/luxury-mcp/src/stdio.rs) разделены read-only `serve_stdio` (`luxury-player`) и shared-gateway `serve_stdio_on_gateway` (`owner_mode = "editor"`, уведомление GUI при коммите).
- **Этап 4 (3D Spatial Audio, UI/DPI, Release Packaging & Soak):**
  - В [audio.rs](../../apps/player/src/audio.rs) и [apps/player/src/main.rs](../../apps/player/src/main.rs) добавлены `spatial_mix` (стереопанорама + затухание по дистанции к `CameraPose3D`) и 3D-события `Step`/`Jump`/`Goal`/`Won`/`Lost` (`MockBackend` unit tests PASS).
  - В [package-player.ps1](../../tools/package-player.ps1) добавлен флаг `-IncludeEditor`; собран и проверен Windows release ZIP `dist/dev-b7962378fcfa4692828b727234d3924c.zip` (`25 739 669` bytes, SHA-256 `bf8236844ffac870318489a4055c6d53fb868841bef6b8c9afedf2b5eba63f0e`; `luxury-player.exe` + `luxury-editor.exe` + `Collect` + `Walk3D` + `THIRD_PARTY_NOTICES.md` + PDB).
- **Итоговая верификация (`RTX 3060`, NVIDIA `621.47`, 2026-12-07):**
  - `./tools/check-docs.ps1`: **PASS** (`17` Markdown, `565` local links).
  - `./tools/build.ps1 -Action verify`: **PASS** (`fmt`, `check --all-targets`, `clippy -D warnings`, **277 passed / 0 failed / 48 ignored**, `luxury-headless` 11 ticks).
  - `./tools/run-3d-suite.ps1 -Backend both -IncludeExtraGpuSuites` → `captures/suite3d-20261207-101854/report.md` (исторический артефакт удалён) (`2,725 GiB`): **Vulkan & DX12 PASS** (`polygon3d_gpu` 6 video scenarios + `p07_stage2_cinematic_pbr_bloom_ssao_and_csm_gpu`, `suite3d_gpu` 12/12, `scene3d_mesh_playable_gpu` 10/10, `luxury-editor` `egui_wgpu_renders` 3/3, `mcp_write_stdio` 1/1):
    - `p01_polygon3d_full_tour_720p` (1280×720, `4× MSAA`, CSM + SSAO + Bloom + readback + AVI): Vulkan **`10,41 ms` (`96,1 FPS`, `76,5` 1% low)** / DX12 **`13,71 ms` (`72,9 FPS`, `57,4` 1% low)**.
    - `s10_stress_48_meshes_120f` (640×360): Vulkan **`3,22 ms` (`310,7 FPS`, `264,2` 1% low)** / DX12 **`4,79 ms` (`208,7 FPS`, `178,6` 1% low)**.
  - Live `--release` (`samples/polygon3d-project`, 600 frames, `1280×720`, `4× MSAA`, cinematic pipeline):
    - Vulkan `Immediate`: `1,44 ms` (**`695,3 FPS`**, `1% low=327,5`, `p95=1,86 ms`, `p99=2,40 ms`, `dropped_ms=0.000`); Vulkan `Fifo`: `1,50 ms` (**`664,8 FPS`**); DX12 `Immediate`: `1,92 ms` (**`521,3 FPS`**, `1% low=247,2`, `p95=2,60 ms`, `p99=3,17 ms`).
    - Release `--smoke` `luxury-editor.exe`: **PASS** (Vulkan & DX12, `frames=8`); M5 `hud_scaling_gpu`: **PASS** (Vulkan & DX12).
    - `./tools/test-archive.ps1 -RequireCollect -RequireWalk3D -NativeCollect -NativeWalk3D -Backend vulkan`: **PASS**; `./tools/soak-headless.ps1 -Cycles 25 -IncludeWalk3D`: **PASS**.
  - `target`: **`8,762 GiB` (`9 408 627 913` bytes)** (`< 12 GiB` stop). Открытые релизные границы 1.0: ручной 15/30-мин интерактивный прогон с screen reader и онлайн `cargo-audit`/подпись.

## Engine Roadmap Phase 0 & Phase 1 (Декомпозиция монолитов, Schema 7 `R*S`/коллайдеры/лестницы/склоны, `OrbitCamera3D` и Gizmos Rotate/Scale) — 2026-12-07

- **Phase 0 (Декомпозиция монолитов по контракту `AGENTS.md`):**
  - Все ключевые production-модули, превышавшие потолок 1000 строк, разнесены по осям ответственности: [cache/mod.rs](../../crates/luxury-render/src/cache/mod.rs), [world3d/mod.rs](../../crates/luxury-runtime/src/world3d/mod.rs), `world2d/{mod,world,tests}.rs`, [scene3d_meshes/mod.rs](../../crates/luxury-runtime/src/scene3d_meshes/mod.rs), [document/mod.rs](../../crates/luxury-scene/src/document/mod.rs), [gateway/mod.rs](../../crates/luxury-scene/src/gateway/mod.rs), [host/mod.rs](../../crates/luxury-mcp/src/host/mod.rs), [tools/mod.rs](../../crates/luxury-mcp/src/tools/mod.rs), `apps/player/src/{main,app,cli,tests}.rs`, `apps/editor/src/window/{mod,frame3d,tests}.rs`.
- **Phase 1 (Schema 7 `rotation_xyzw`/`scale`/`shape`, ориентированная 3D-физика, `OrbitCamera3D`, Editor Gizmos):**
  - **Схема и MCP ([document/mod.rs](../../crates/luxury-scene/src/document/mod.rs), [gateway/types.rs](../../crates/luxury-scene/src/gateway/types.rs), [tools/schemas.rs](../../crates/luxury-mcp/src/tools/schemas.rs)):** `SCENE_SCHEMA_VERSION = 7`; добавлены `ColliderShape3D::{Box, Capsule, Sphere}`, `rotation_xyzw`, `scale` (`Body3DDocument`, `Body3DInput`, `Operation::SetBody3D`, `Body3DView`, MCP JSON Schema / wire DTO), обратная совместимость со схемами `< 7` сохранена.
  - **Ориентированная 3D-физика и камера ([world3d/obb.rs](../../crates/luxury-runtime/src/world3d/obb.rs), [world3d/collision.rs](../../crates/luxury-runtime/src/world3d/collision.rs), [world3d/solver.rs](../../crates/luxury-runtime/src/world3d/solver.rs), [world3d/character.rs](../../crates/luxury-runtime/src/world3d/character.rs), [camera3d.rs](../../crates/luxury-runtime/src/camera3d.rs), [pose.rs](../../crates/luxury-runtime/src/scene3d_meshes/pose.rs)):** 15-осевой OBB-vs-OBB SAT, `Capsule`/`Sphere` узкая фаза и `raycast`, автошаг по лестницам (`STEP_HEIGHT = 0.42 м`), подъём и стойка без соскальзывания на склонах (`MAX_WALKABLE_SLOPE_COS`, 46°), `COYOTE_TIME_SECS = 0.10`, `JUMP_BUFFER_SECS = 0.12`, полное применение `R * S` в `fit_body_transform`, третья-лицо `OrbitCamera3D` (mouse drag orbit в [apps/player/src/app.rs](../../apps/player/src/app.rs), zoom wheel, raycast occlusion pull-in).
  - **3D-редактор ([picking3d.rs](../../apps/editor/src/picking3d.rs), [ui.rs](../../apps/editor/src/ui/mod.rs), [window/mod.rs](../../apps/editor/src/window/mod.rs)):** `GizmoMode::{Translate, Rotate, Scale}` (`W`/`E`/`R`), `axis_plane_angle`, ориентированный `pick_body3d`, поля `rotation (deg)`, `scale`, `shape` (`Box`/`Capsule`/`Sphere`) в Inspector.
  - **Полигон и верификация (`RTX 3060`):** `samples/polygon3d-project` обновлён в [generate_polygon3d.py](../../tools/generate_polygon3d.py) до Schema 7 (**45** 3D-мешей: капсульный `TestBot`, `ChromePillar_1..8` `Capsule`, `RampWest` 18°, лестница `StairStep_1..4`, повернутые барьеры `AngledBarrier_1..2`); `./tools/build.ps1 -Action verify` **PASS**; `./tools/check-docs.ps1` **PASS**; `./tools/run-3d-suite.ps1 -Backend both -PolygonOnly` → `captures/suite3d-20261207-142337/report.md` (исторический артефакт удалён) (**8/8 Vulkan PASS** включая `p08` `107,9 FPS` avg / `99,1 FPS` 1% low, **8/8 DX12 PASS** включая `p08` `80,7 FPS` avg / `75,6 FPS` 1% low); `luxury-editor` GPU + `mcp_write_stdio` **4/4 PASS** (Vulkan и DX12); `target`: `8,790 GiB` (`9 438 475 173` bytes).

## Земная 3D-физика в единицах СИ, Schema 10, 6-DOF рендер, камера-относительное управление и физические импакты — 2026-12-07

- **Архитектура `world3d/` ([earth.rs](../../crates/luxury-runtime/src/world3d/earth.rs), [materials.rs](../../crates/luxury-runtime/src/world3d/materials.rs), [body.rs](../../crates/luxury-runtime/src/world3d/body.rs), [obb.rs](../../crates/luxury-runtime/src/world3d/obb.rs), [collision.rs](../../crates/luxury-runtime/src/world3d/collision.rs), [solver.rs](../../crates/luxury-runtime/src/world3d/solver.rs), [character.rs](../../crates/luxury-runtime/src/world3d/character.rs)):**
  - Полностью собственная декомпозированная 3D-физика СИ без сторонних крейтов (`unsafe_code = "forbid"`): стандартное ускорение Земли $g = 9.80665\,\text{м/с}^2$, плотность воздуха на уровне моря $\rho_{\text{air}} = 1.225\,\text{кг/м}^3$, аналитические тензоры инерции и квадратичное аэродинамическое сопротивление, материалы (`Concrete`, `Wood`, `Steel`, `Rubber`, `Ice`, `Soil`), Sweep-and-Prune + точный `ContactManifold` (`Box`/`OBB`, `Capsule`, `Sphere`) с отсечением Сазерленда — Ходжмена, CCD/TOI через Conservative Advancement и 2-подшаговый 6-DOF PGS-солвер с трением Кулона, split-impulse и island sleep/wake.
  - Единый источник правды о позе тела — `(position, rotation)`, `(char_id, dynamic)` сцепка в солвере без проникновения и bevel-aware автоподъём капсулы и бокса по низким ступеням (`STEP_HEIGHT = 0.42 м`).
- **Рендер 6-DOF OBB, управление от камеры и импакты ([scene3d.rs](../../crates/luxury-render/src/scene3d.rs), [movement.rs](../../apps/player/src/movement.rs), [audio.rs](../../apps/player/src/audio.rs), [play3d.rs](../../crates/luxury-runtime/src/play3d.rs)):**
  - Добавлены `OrientedBox3` и `scene3d_oriented_quads_clipped` для честной проекции и клиппинга 6-DOF OBB в редакторе и debug-рамках.
  - Добавлены `MovementKeys::input_3d_relative` (камера-относительный WASD), `Move3D::sprint` (`SPRINT_SPEED_MULTIPLIER = 1.45`), `Move3D::move_xz_milli`, физические события столкновений `ContactEvent3D`, `GameHooks3D::on_impact` и пространственный звук удара `audio::Cue::Impact`.
- **Schema 10 СИ-физика end-to-end ([physics3d.rs](../../crates/luxury-scene/src/document/physics3d.rs), [schemas.rs](../../crates/luxury-mcp/src/tools/schemas.rs), [ui_physics3d.rs](../../apps/editor/src/ui_physics3d.rs)):**
  - `SCENE_SCHEMA_VERSION = 10`: поля `material`, `mass_kg`, `restitution`, `friction` на `Body3DDocument` и `air_density` на `Scene3D`, полная валидация и undo-история через `CommandGateway`, паритет в MCP JSON Schema / wire DTO и панель в Inspector редактора; `samples/polygon3d-project/main.scene.json` обновлён до Schema 10 (`PhysicsCrate_1`: `wood`, `28.0 кг`).
- **Верификация (2026-12-07, после финальных правок):**
  - `./tools/build.ps1 -Action verify` **PASS**: `fmt --check`, `check --workspace --all-targets`, `clippy --workspace --all-targets -- -D warnings`, полный прогон `cargo test --workspace` (`luxury-core` `14/14`, `luxury-assets` `13/13`, `luxury-render` `28/28`, `luxury-runtime` `82/82`, `luxury-scene` `47+12+2+1`, `luxury-mcp` `30/30`, `luxury-editor` `17/17`, `luxury-player` `22+11` + integration-сьюты, `game-sdk-template` `1/1`), `luxury-headless` `11`-tick smoke.
  - `./tools/run-3d-suite.ps1 -Backend both -NoVideo -IncludeExtraGpuSuites` **PASS** на **обоих** бэкендах (Windows 11 / `RTX 3060`):
    - **Vulkan:** `polygon3d_gpu` `10/10` (`p01` 720p `89.1 FPS` avg), `suite3d_gpu` `12/12`, `scene3d_mesh_playable_gpu` `10/10`, `luxury-editor` GPU `3/3`, `mcp_write_stdio` `1/1`.
    - **DX12:** `polygon3d_gpu` `10/10` (`p01` 720p `67.5 FPS` avg), `suite3d_gpu` `12/12`, `scene3d_mesh_playable_gpu` `10/10`, `luxury-editor` GPU `3/3`.
  - `./tools/check-docs.ps1` **PASS**; `target`: **`9,994 GiB` (`10 731 431 793` bytes)** (`< 12 GiB` stop).
- **Доработка посадки меша, теней и отзывчивости управления (2026-12-07):**
  - В [pose.rs](../../crates/luxury-runtime/src/scene3d_meshes/pose.rs) `fit_body_transform` переведён на поосный uniform-fit с посадкой низа на `-half_extents[1]` (`TestBot min_y = 0.000 м` на полу); уменьшен shadow peter-panning ([lights.rs](../../crates/luxury-runtime/src/scene3d_meshes/lights.rs) `0.00022`/`0.0004`, [mesh/mod.rs](../../crates/luxury-render/src/mesh/mod.rs) `normal_bias = 0.85 * texel`); в [generate_polygon3d.py](../../tools/generate_polygon3d.py) добавлено вертикальное опускание таза в `Walk`-клипе `bot_character.gltf`, `TestBot` сужен до `[0.46, 1.0, 0.46]`, `speed = 5.5`, камера `eye = [0, 4.6, 10.6]`.
  - В [character.rs](../../crates/luxury-runtime/src/world3d/character.rs), [play3d.rs](../../crates/luxury-runtime/src/play3d.rs), [camera3d.rs](../../crates/luxury-runtime/src/camera3d.rs), [mod.rs](../../crates/luxury-runtime/src/world3d/mod.rs), [gltf/mod.rs](../../crates/luxury-assets/src/gltf/mod.rs), [pose.rs](../../crates/luxury-runtime/src/scene3d_meshes/pose.rs) и [app.rs](../../apps/player/src/app.rs): активный разгон/торможение от $\mu$ (`3.8x`/`4.8x`), `AIR_CONTROL = 0.58g`, `JUMP_SPEED = 4.60`, усреднение контактного плеча по `ContactManifold`, `World3D::bodies_overlap`, `TURN_RATE = 4π`, устранение скачка орбиты при первом клике, вращение камеры по ЛКМ и ПКМ, `FOLLOW_RESPONSE = 12.0`, и сохранение rest-трансляций суставов в `StaticModel::{rest_trs, sample_clip, blend_poses}` (фикс схлопывания ног/рук в статической idle-позе при `walk_weight = 0`).
  - **Финальная верификация после всех правок:** `./tools/build.ps1 -Action verify` **PASS** (`luxury-assets` **`14/14`**, `luxury-runtime` **`85/85`**, `luxury-player` `22+11` и все integration specs, `luxury-scene` `47+12+2+1`, `luxury-mcp` `30/30`, `luxury-render` `28/28`, `luxury-editor` `17/17`, `game-sdk-template` `1/1`, `luxury-headless` `11`-tick smoke); `./tools/run-3d-suite.ps1 -Backend both -NoVideo -IncludeExtraGpuSuites` **PASS** (**Vulkan**: `polygon3d_gpu` `10/10` w/ `p01` `86.5 FPS`, `suite3d_gpu` `12/12`, `scene3d_mesh_playable_gpu` `10/10`, `luxury-editor` GPU `3/3`, `mcp_write_stdio` `1/1`; **DX12**: `polygon3d_gpu` `10/10` w/ `p01` `65.0 FPS`, `suite3d_gpu` `12/12`, `scene3d_mesh_playable_gpu` `10/10`, `luxury-editor` GPU `3/3`); `target`: **`10,320 GiB` (`11 081 395 568` bytes)**.

## AAA Engine Wave 1 & Wave 2 (Memory/DAG/RenderGraph/Hi-Z/Clustered/CSM4 + Open-World Terrain/Foliage/Water/GJK-EPA) — 2026-12-07

- **Wave 1 (Core Allocators/DAG, RenderGraph, Clustered Forward+, Hi-Z Culling, 4-Cascade CSM + SSAO Contact Shadows, BVH + Islands):**
  - `luxury-core`: [memory.rs](../../crates/luxury-core/src/memory.rs) (`SlotArena`, `ByteArena`, `ScratchPool`), [task_graph.rs](../../crates/luxury-core/src/task_graph.rs) (`TaskGraph`), [jobs.rs](../../crates/luxury-core/src/jobs.rs) (**`19/19`** PASS).
  - `luxury-render`: [allocator.rs](../../crates/luxury-render/src/allocator.rs), [graph/mod.rs](../../crates/luxury-render/src/graph/mod.rs), [clustered.rs](../../crates/luxury-render/src/clustered.rs) + [cluster_cull.wgsl](../../crates/luxury-render/src/cluster_cull.wgsl) (`16×9×24` froxels, `MAX_LOCAL_LIGHTS = 1024`), [culling.rs](../../crates/luxury-render/src/culling.rs) + `hiz_{copy,downsample}.wgsl` + [gpu_cull.wgsl](../../crates/luxury-render/src/gpu_cull.wgsl), [shadow.rs](../../crates/luxury-render/src/shadow.rs) (4-cascade CSM + screen-space contact shadows).
  - `luxury-runtime`: [bvh.rs](../../crates/luxury-runtime/src/world3d/bvh.rs) (SAH `DynamicBvh` + `CollisionFilter`), [islands.rs](../../crates/luxury-runtime/src/world3d/islands.rs) (Union-Find + parallel velocity PGS).
- **Wave 2 (Open-World Schema 11, Floating Origin, 64 m Streaming, CDLOD Terrain, GPU Foliage & Octahedral Impostors, AAA Water + Buoyancy, Physics 2.0 GJK/EPA & TriangleMesh):**
  - [world.rs](../../crates/luxury-scene/src/document/world.rs): `SCENE_SCHEMA_VERSION = 11` (`WorldOrigin3DDocument`, `TerrainDocument`, `WaterVolumeDocument`), `MAX_SCENE_BYTES = 8 MiB`.
  - [origin.rs](../../crates/luxury-runtime/src/world3d/origin.rs), [streaming.rs](../../crates/luxury-runtime/src/streaming.rs), [terrain.rs](../../crates/luxury-runtime/src/terrain.rs), [heightfield.rs](../../crates/luxury-runtime/src/world3d/heightfield.rs): `f64` Floating Origin с выравниванием на `64 м`, асинхронный `64×64 м` `StreamingManager` (`<= 4 MiB/frame`), `HeightfieldCollider` с hole-масками пещер и DDA raycast.
  - [terrain.rs](../../crates/luxury-render/src/terrain.rs) + [terrain.wgsl](../../crates/luxury-render/src/terrain.wgsl), [foliage.rs](../../crates/luxury-render/src/foliage.rs) + `foliage{,_scatter}.wgsl`, [impostor.rs](../../crates/luxury-render/src/impostor.rs), [water.rs](../../crates/luxury-render/src/water.rs) + [water.wgsl](../../crates/luxury-render/src/water.wgsl), [warmup.rs](../../crates/luxury-render/src/cache/warmup.rs).
  - [buoyancy.rs](../../crates/luxury-runtime/src/world3d/buoyancy.rs), [gjk.rs](../../crates/luxury-runtime/src/world3d/gjk.rs), [trimesh.rs](../../crates/luxury-runtime/src/world3d/trimesh.rs): 4-октавная гидродинамическая плавучесть `WaterVolumeRuntime`, `ConvexHullCollider` (GJK/EPA + отсечение граней), `StaticTriangleMeshCollider` (SAH BVH + сглаживание смежных рёбер).
- **Верификация Wave 2 (Windows 11 / RTX 3060, 2026-12-07):**
  - `./tools/build.ps1 -Action verify` **PASS** (`luxury-runtime` **`94/94`**, `luxury-render` **`38/38`**, `luxury-scene` **`48+12+2+1`**, все 10 крейтов workspace + `luxury-headless`).
  - `cargo test -p luxury-render -- --ignored --test-threads=1` (Vulkan & DX12): **`10/10` PASS** на обоих бэкендах (включая `cdlod_terrain_height_splat_and_cave_hole_on_gpu`, `gpu_foliage_scatter_and_octahedral_impostor_on_gpu`, `gerstner_water_refraction_foam_and_buoyancy_on_gpu`, `clustered_forward_plus_300_lights_on_gpu`, `hiz_occlusion_culling_drops_5000_hidden_meshes_on_gpu`).
  - `./tools/run-3d-suite.ps1 -Backend both -NoVideo -IncludeExtraGpuSuites` **PASS** (**Vulkan**: `polygon3d_gpu` **`10/10`** `p01` `55.2 FPS`, `suite3d_gpu` **`12/12`** `s11` `151.2 FPS`, `scene3d_mesh_playable_gpu` **`10/10`**, `luxury-editor` GPU **`3/3`**, `mcp_write_stdio` **`1/1`**; **DX12**: `polygon3d_gpu` **`10/10`** `p01` `35.1 FPS`, `suite3d_gpu` **`12/12`** `s11` `84.9 FPS`, `scene3d_mesh_playable_gpu` **`10/10`**, `luxury-editor` GPU **`3/3`**). `target`: **`10,430 GiB` (`11 199 134 645` bytes)**.

## Правило обновления



У каждой закрытой задачи — команда/сценарий, дата/окружение, результат и ограничения. Размеры и benchmark numbers здесь исторические, не обещание неизменного размера. После нового изменения повторять затронутые checks. Не отмечать M1 завершённым из-за работающего headless примера.


