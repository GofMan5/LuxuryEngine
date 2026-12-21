# Сборка, проверка и контроль диска

## Текущая основа

[Workspace](../../Cargo.toml): `luxury-core`, `luxury-headless`, `luxury-render`, `luxury-player`, `luxury-scene`. Core без внешних crates; player требует закреплённые winit/wgpu/pollster. [Toolchain](../../rust-toolchain.toml): Rust 1.99.0, rustfmt, clippy. Проверенная локальная среда — Windows и PowerShell 5.1; PowerShell 7+ рекомендован и необходим для Linux wrapper. MSVC target требует Visual Studio C++ Build Tools/Windows SDK, GNU/Linux — штатный linker/C toolchain. Не устанавливать их автоматически.

Если toolchain отсутствует, rustup proxy способен запросить сеть даже при `cargo --offline`: offline относится к Cargo dependencies. В offline/ограниченной среде сначала убедиться, что `rustc --version`, `cargo --version`, `cargo fmt --version`, `cargo clippy --version` работают. Пустой PATH для `pwsh` не мешает вызвать `./tools/build.ps1` из Windows PowerShell.

## Поддерживаемые команды

Из корня репозитория в PowerShell:

```powershell
./tools/build.ps1 -Action check                    # адресно luxury-core
./tools/build.ps1 -Action check -Package luxury-headless
./tools/build.ps1 -Action build -Package luxury-player
./tools/smoke-player.ps1 -Backend auto             # GPU обязателен, host deadline 30s
./tools/build.ps1 -Action test
./tools/build.ps1 -Action clippy
./tools/build.ps1 -Action fmt                      # check, не изменение форматирования
./tools/build.ps1 -Action run                      # только headless timing sample
./tools/build.ps1 -Action verify                   # весь workspace + smoke
./tools/build.ps1 -Action report
./tools/test-build.ps1                             # negative checks wrapper после verify
```

`verify` последовательно выполняет fmt check, check all targets, clippy -D warnings, tests, headless run. Всё Cargo — `--offline --locked`. Для `-Action build` поддерживается `-Profile dev|release` (по умолчанию dev). Другие actions не принимают release profile. Arbitrary cargo args и clean через wrapper не предусмотрены.

Форматирование после редактирования: `cargo fmt --all`, затем wrapper verify. При изменении manifest обновить lockfile отдельно: при наличии cached index `cargo generate-lockfile --offline`. На новой машине выполнить `cargo fetch --locked` перед offline сборкой; добавление новых crates требует согласованного fetch, не автоматического install/fetch в wrapper. Cargo.lock не удалять для исправления ошибки.

Linux без PowerShell, либо диагностика wrapper:

```sh
cargo fmt --all -- --check
cargo check --offline --locked --workspace --all-targets
cargo clippy --offline --locked --workspace --all-targets -- -D warnings
cargo test --offline --locked --workspace
cargo run --offline --locked -p luxury-headless
du -sh target
```

Эти прямые команды обходят wrapper lock/лимиты: использовать только одному владельцу сборки и обязательно измерить target до/после. Это не альтернативный способ игнорировать превышенный лимит.

## Project inspection без окна

После `build -Package luxury-player`: `./target/debug/luxury-player.exe --validate-project ./samples/sprite-project`. Этот отдельный read-only режим не требует presentation asset/display/GPU; ошибки проекта не переходят к запуску окна. [Project format](PROJECT_FORMAT.md) описывает limits/совместимость и нерешённые TOCTOU/ownership границы. Sample — документ с sprite reference, ещё не playable game.

Локальный JSON query (также без окна/GPU/PNG decode):

```powershell
./target/debug/luxury-player.exe --query-project ./samples/sprite-project --offset 0 --limit 50
./target/debug/luxury-player.exe --query-project ./samples/sprite-project --entity c72ed443-2b46-44ed-aab3-855b1a8f6b5c
```

1..200 entities/page, UUID order, total/next_offset, allowlisted names/parent/local transform; 256KiB полный response. Отдельные CLI запуски перезагружают project: offset **не consistent cursor**. In-process snapshot API имеет отдельный opaque cursor. Это local inspection trusted/quiescent project, не полный MCP API и не authoring host; read-only MCP описан ниже. [Контракт/ограничения](PROJECT_FORMAT.md). Read-only tests запускают дочерний query process и сравнивают project bytes без GPU/окон.

### CPU runtime projection and gameplay simulation

```powershell
./target/debug/luxury-player.exe --runtime-smoke --project ./samples/sprite-project
./target/debug/luxury-player.exe --simulate-project --project ./samples/sprite-project
./target/debug/luxury-player.exe --simulate-game --project ./samples/collect-project
```

`--runtime-smoke` повторно валидирует scene, строит `luxury_runtime::RuntimeWorld`, проверяет matrices и `sprite_instances()` и печатает только IDs/counts: `event=runtime_ready ... schema=... entities=... roots=... finite_world_transforms=... sprites=...`. Окно, GPU, PNG decode и presentation asset не нужны.

`--simulate-project` использует authored scene schema 2 (`gameplay.player/move_speed/camera`), создаёт `RuntimeRunner` с фиксированным шагом 10 ms, подаёт digital right input на 120 шагов и проверяет, что player прошёл `move_speed*1.2 s` (tolerance 1e-3) и активная camera следует за его world position. Вывод — `event=simulation_complete ... ticks=120 player_x=... camera_x=...`, только UUID/числа. Окно, GPU, устройства ввода, PNG decode и запись в проект не выполняются.

`--simulate-game` использует scene schema 4 (`trigger kind=goal|hazard`) на `samples/collect-project`: двигает player вправо до победы (не более 600 ticks), проверяет все goals, заморозку tick/position после terminal state, затем `restart_game()` и `status=playing`, `goals=0/N`, `tick=0`, authored position и zero input. Вывод — `event=game_simulation_complete ... status=won goals=2/2 ... restart_*`. Это CPU acceptance правил, не визуальная игра.

Все три флага требуют `--project` и несовместимы с `--smoke`, `--backend`, `--validate-project`, `--mcp-stdio`, `--query-project`, `--check-owner` и друг с другом. Это CPU проверки, **не законченная игра**: camera follow-offset, audio asset pipeline, music track и rendered HUD/pause UI отсутствуют; pause/restart/mute keys, HUD data model и generated Kira cues существуют только в native session и не проверены через эти флаги. Controller/Camera2D, collision и game rules проверяются unit-тестами `luxury-runtime` и process-тестами. [Process tests](../../apps/player/tests/runtime_cli.rs), [формат](PROJECT_FORMAT.md).

Обычный `./target/debug/luxury-player.exe --project ./samples/sprite-project` (без `--smoke`) теперь исполняет CPU loop: `RuntimeRunner` с шагом 10 ms и максимум 8 steps/100 ms frame, физические WASD/стрелки на event thread, `set_sprite_camera` и обновление только vertex stream каждый кадр. Потеря фокуса очищает input; `StepPlan.steps/dropped` печатаются как `event=playback_metrics` при выходе. `P` ставит/снимает pause, `R` перезапускает run, `M` переключает mute; controls очищают movement snapshot, pause/terminal исполняют zero ticks без catch-up. `PlayHud` (`status`, goals, derived elapsed, paused) рисуется экранным 5×7 bitmap overlay (`GOALS`, `TIME`, controls hint и центральный баннер `PAUSED` / `YOU WIN` / `GAME OVER`) поверх world sprites через `Renderer::set_overlay`/`set_overlay_quads`, а переходы печатаются как `event=game_status|game_pause|game_restart`; audio cues (`Goal`/`Won`/`Lost`) синтезируются через `kira 0.12.6` (`CpalBackend`), отказ аудиоустройства не фатален (`event=audio_unavailable`). Escape закрывает окно. Окно всё ещё нужно для presentation; **этот GPU path и реальный audio output в текущей среде не исполнялись**, визуальное прохождение и звук не проверены. `PlaySession` проверен CPU unit tests на samples, `hud` layout/atlas — CPU unit tests без GPU, а `AudioEngine` — `MockBackend` unit tests без audio hardware.

### Read-only MCP stdio

```powershell
./target/debug/luxury-player.exe --mcp-stdio --project ./samples/sprite-project
```

Команда предназначена MCP-клиенту: stdin/stdout — MCP 2025-11-25 frames, stderr — startup/stop logs. Окно, GPU и PNG decode не запускаются; owner lock берётся до чтения snapshot. Ровно три tools: `host.info`, `scene.list`, `entity.get`; mutations/assets/diagnostics/jobs/save/undo отсутствуют. `--mcp-stdio` требует `--project` и несовместим с `--smoke`, `--backend`, `--validate-project`, `--query-project`, `--check-owner`; ошибка выявляется до GPU/host. Один owner: второй процесс получает `PROJECT_BUSY`. Не запускать этот режим как игру и не ждать от него окна. [Контракт](../mcp/SPEC.md), [process test](../../apps/player/tests/mcp_stdio.rs).

### Momentary owner check (Windows)

`./target/debug/luxury-player.exe --check-owner ./samples/sprite-project` берёт OS lock **до** загрузки metadata и отпускает при возврате; не запускает окно/GPU/PNG decode. В отличие от query/validator может создать persistent `.luxury-owner.lock`, не удаляет/обнуляет существующий. `PROJECT_BUSY` — отдельный nonzero отказ без takeover, прочие I/O/load ошибки не маскируются под Busy. Только trusted/quiescent tested local FS: mapped network drive не детектируется автоматически, не выбирать сетевой root. Другие OS Unsupported. Это не долговременный authoring/MCP host; MCP stdio режим отдельный и держит owner только на lifetime процесса; [полный scope и process tests](PROJECT_FORMAT.md).

Четыре CLI process tests (project/query/owner/runtime) используют [bounded child runner](../../apps/player/tests/common/mod.rs): 10s deadline, stdout≤300KiB/stderr≤16KiB, direct owned child kill+wait на timeout/unwind. MCP stdio test имеет собственные 20s send/receive deadlines и drain stderr до EOF. Window/GPU tests по-прежнему только opt-in. Owner hold helper — ignored test, запускается самим integration test с READY barrier/parent8s timeout и15s post-READY holding deadline; не запускать весь test suite с `--ignored`, это также запустит GPU test.

## Release package и внешний asset

`./tools/build.ps1 -Action build -Package luxury-player -Profile release` создаёт optimized executable с line-table symbols. Build action для player копирует [presentation asset](../../assets/clear-color.txt) в assets рядом с бинарником; прямые Cargo команды staging не делают. Player читает его относительно `current_exe`, никогда не ищет в CWD/checkout. Формат `luxury-clear-v1` + четыре linear RGBA числа [0,1], UTF-8, максимум 256 bytes; NaN/Inf, лишние поля и неизвестная версия отвергаются до окна/GPU. Это временный presentation формат M1, не scene API M2.

```powershell
$package = ./tools/package-player.ps1
./tools/test-package.ps1 -PackageDirectory $package.PackageDirectory -Headless
```

[package-player.ps1](../../tools/package-player.ps1) создаёт Windows ZIP или Linux `tar.gz` (с правом запуска у `luxury-player`). По умолчанию новая UUID-папка в dist; можно указать отсутствующий OutputDirectory. Состав: executable, asset, README, SHA-256 manifest с Cargo.lock digest. `-IncludeSymbols` поддерживается только для Windows. Лимит sources 512 MiB, запрет overwrite/reparse. Артефакт development-only: без upload/install, разрешения на публичное распространение или заявления об authenticity; checksum — не подпись.

[test-package.ps1](../../tools/test-package.ps1) сверяет allowlisted inventory/hashes, копирует доверенный пакет в новый Unicode/spaces путь в TEMP вне checkout и запускает с несвязанным CWD и system PATH. С `-Headless` — запуск `--help` и, если включён Collect, отдельная CPU-симуляция `--simulate-game`, без декодирования PNG или GPU. На Linux права запуска проверяются на распакованном и перенесённом файлах; для упаковки и проверки нужны GNU tar и coreutils (`chmod`, `stat`, `test`, `cp`). На свободном desktop без `-Headless` выполняются GPU smoke и missing/version-corrupt/257-byte asset errors: для Linux явно передайте `-Backend vulkan`, для Windows — `-Backend dx12` или `-Backend vulkan` для записи каждой конфигурации отдельно (без флага — `auto`). Для оконного `--project` флаг плеера `--no-audio` пропускает открытие аудиоустройства только для текущего запуска (`event=audio_disabled reason=cli`). Это не настройка mute и не симуляция отказа устройства. `-NativeCollect` добавляет bounded `--smoke --project samples/collect-project` к нативной проверке; он требует полного набора файлов Collect и проверяет project presentation вместе с smoke. К `test-package.ps1 -NativeCollect` можно добавить `-NoAudio`: скрипт передаёт плееру `--no-audio`, требует `audio_disabled` и отклоняет `audio_ready`/`audio_unavailable`. Настройки дочернего процесса изолированы во временной папке проверки. Логи также показывают, поднялся ли default audio device (`event=audio_ready`) или сработал non-fatal fallback (`event=audio_unavailable`). Проверка требует одноимённый backend в логе, если он задан явно, минимум восемь presented frames, resize 800×450 и zero-size guard. `-Backend` несовместим с `-Headless`. Каждый child — owned Process с 30s deadline, логами до 1 MiB на stream. Копия и evidence сохраняются; автоматической очистки нет.

Пример выше проверяет staging directory. Для того же архивного round-trip, что и в [CI](../../.github/workflows/ci.yml), используйте [test-archive.ps1](../../tools/test-archive.ps1) на доверенном архиве, не на неизвестном скачанном пакете:

```powershell
$lockHash = (Get-FileHash -LiteralPath 'Cargo.lock' -Algorithm SHA256).Hash
./tools/test-archive.ps1 -ArchivePath $package.ArchivePath -ExpectedLockSha256 $lockHash
```

Скрипт распаковывает ZIP или `tar.gz` в новый TEMP, сверяет хеш lockfile до запуска плеера и проверяет Linux shared libraries через `ldd`. Архив, распаковка и логи идентифицируются в отчёте. Для архива Collect передайте `-RequireCollect`, для 3D Walk3D (`samples/gltf-walk-project`) — `-RequireWalk3D`; на свободном GPU desktop можно добавить `-NativeCollect` и/или `-NativeWalk3D` с `-Backend dx12` или `-Backend vulkan`, чтобы тот же archive round-trip включил нативный project presentation и smoke. Также CI меняет один байт ассета в распакованной временной копии и требует отказ по SHA-256 (а при `-RequireCollect`/`-RequireWalk3D` проверяет отказ на отсутствующем файле sample); на Linux отдельно снимает права запуска и требует отказ до переноса бинарника. Эти проверки не запускают GPU. Ubuntu runner устанавливает `pkg-config` и `libasound2-dev` для CPAL/ALSA. На одноразовом Linux runner без PowerShell [package-player-linux.sh](../../tools/package-player-linux.sh) выполняет offline locked release staging через bash/Python. Сначала отдельно подготовьте `cargo fetch --locked`; упаковщик не скачивает зависимости сам. Вызов `bash tools/package-player-linux.sh <output> true true true` включает Collect, Walk3D и `THIRD_PARTY_NOTICES.md` (`false` по умолчанию). Затем проверьте фактически распакованный архив через Linux PowerShell verifier; если Cargo запускается напрямую, измерьте единственный `target` до и после. Это не чистый пользовательский desktop, не Linux present и не приёмка игры. Для bounded CPU soak распакованного пакета можно выполнить `./tools/soak-headless.ps1 -PackageDirectory <dir> -Cycles 20 -IncludeWalk3D`: каждый цикл требует win/restart 2D Collect и 3D Walk3D, отдельный CWD, 15 s deadline и сверяет SHA-256 всех sample files; окно/GPU/audio не запускаются.

Чтобы упаковать [Collect](../../samples/collect-project/luxury.project.json), передайте упаковщику `-IncludeCollect`; для 3D [Walk3D](../../samples/gltf-walk-project/luxury.project.json) и notices — `-IncludeWalk3D -IncludeNotices`. Распакуйте архив и вызовите верификатор с `-Headless -RequireCollect`: ожидаются `PassedCases=2`, победа с двумя целями, reset счёта/тика и неизменные SHA-256 трёх файлов sample после прогона. Пакеты без sample совместимы и возвращают `PassedCases=1` без `-RequireCollect`; частичный набор отклоняется. После headless smoke можно запустить игру командой `<player> --project <абсолютный путь к samples/collect-project>`. GPU glTF/PBR suites запускайте последовательно: `cargo test --offline --locked -p luxury-player --test gltf_mesh_gpu -- --ignored --nocapture --test-threads=1` с `LUXURY_TEST_BACKEND=dx12`, затем повторно с `vulkan`; параллельный запуск device tests не является поддержанным сценарием. Автоматический CI на push/PR сохраняет базовый архив. На подготовленном репозитории можно запустить `bootstrap` вручную с `collect=true`, чтобы проверить архив Collect вместо базового на Windows и Linux; это opt-in headless, не публикация артефакта и не приёмка окна/звука. Реальная приёмка описана в [плане исполнения](../project/EXECUTION_PLAN.md).

## Static sprite presentation

```powershell
./tools/build.ps1 -Action build -Package luxury-player
./tools/smoke-player.ps1 -Project ./samples/sprite-project -Backend dx12
./tools/smoke-player.ps1 -Project ./samples/sprite-project -Backend vulkan
```

Эти команды открывают окно/используют GPU: не запускать, пока пользователь играет или просит не трогать desktop/GPU.

Opt-in GPU readback test (не headless CI, также использует GPU):

```powershell
$env:LUXURY_TEST_BACKEND='dx12' # затем повторить с vulkan
cargo test --offline --locked -p luxury-render sprite_pixels -- --ignored --nocapture
./tools/build.ps1 -Action report
Remove-Item Env:LUXURY_TEST_BACKEND
```

Тест рисует asymmetric2×2 texture + half-alpha overlay + opaque mid-gray source swatch в64×64 sRGB target и проверяет readback pixels с допуском2: UV orientation, linear blending/sRGB encoding и painter order. Он не доказывает screenshot OS surface. Smoke отдельно проверяет submit/present и resize; [контракт presentation](PROJECT_FORMAT.md). На текущем M2-02 срезе GPU тесты ещё не выполнялись; встроенный shader проверяется CPU-only Naga validation в обычных unit tests.

Обычный `--project` presentation больше не считает world transforms в scene crate: `luxury-runtime` отдаёт painter-order `SpriteInstance` (texture UUID + world corners), `luxury-scene` только декодирует bounded PNG textures в `TextureCatalog`. Runtime camera view передаётся в renderer как `SpriteCamera` (center/span); authored gameplay задаёт стартовый center/span, culling/animation/camera follow пока нет; без gameplay default camera — center (0,0), span 6 m. Shader/uniform path проверен unit/naga, **не GPU**. `--runtime-smoke`, `--simulate-project` и `--simulate-game` проверяют projection/gameplay/rules без GPU/окна.

## Native player smoke

[smoke-player.ps1](../../tools/smoke-player.ps1) запускает уже собранный player, ждёт максимум 30 секунд и завершает только созданный им процесс при зависании (включая driver init). В приложении дополнительный deadline 20 секунд. Успех требует минимум 8 presented frames, реального `Resized(800,450)` события и zero-size guard/restore. Это не pixel readback и не реальный OS minimize; ручные minimize/restore, close/Escape, DPI, suspend и GPU failure injection остаются отдельными проверками.

Интерактивно: `./target/debug/luxury-player.exe`; `--help`, `--backend auto|dx12|vulkan`. Linux — бинарник без `.exe`. Автовыбор ограничен DX12/Vulkan, software adapters не запрещены: проверяйте adapter type в stderr. Рендер ограничен 8192 pixels на ось и device limit; неподдерживаемый размер возвращает ошибку. Потеря surface обрабатывается восстановлением; device loss/validation/OOM — диагностикой и выходом, не обещанием полного recovery.

Native init пока синхронный через pollster; интерактивный запуск не имеет watchdog на зависание драйвера. `--project` режим теперь потребляет `RuntimeRunner`/FixedClock: event thread снимает WASD/стрелки и one-shot `P`/`R`, `draw` ограничивает elapsed 100 ms и исполняет до 8 fixed steps; fixed-step simulation в окне управляется runtime, pause/terminal останавливают ticks. Collision, базовые game rules и HUD data model реализованы, но rendered HUD, camera follow-offset и audio отсутствуют, а GPU execution path не проверялся в текущей среде.

Для Linux нужны оконная сессия X11/Wayland, loader/driver Vulkan и соответствующие системные runtime libraries (включая xkbcommon для ввода). Cross-platform CI только compile/headless — не подтверждение этих runtime условий.

## Как устроен контроль

[tools/build.ps1](../../tools/build.ps1) держит exclusive file handle локального build lock, проверяет отсутствие reparse points в target и считает logical bytes файлов (не физически выделенные кластеры). Порог warning 8 GiB, stop 12 GiB. Thresholds доступны для тестов/осознанной настройки, не для молчаливого обхода политики.

Один `target/` используется и как Cargo target-dir, и как intermediate build-dir через [.cargo/config.toml](../../.cargo/config.toml). Wrapper локально закрепляет эти пути environment variables и возвращает старые значения после завершения; внешний override отвергается. Не управляет sccache/RUSTFLAGS/global Cargo caches. Недоверенный `.cargo/config.toml` может исполнять wrappers/build scripts: build script **не security sandbox**, запускается только для доверенного репозитория.

Wrapper не удаляет файлы. Он сообщает размер до/после успешного или неуспешного Cargo invocation. При превышении после build возвращает ошибку, сохраняя результаты для диагностики. Отчёт доступен даже выше порога. OS lock работает только между wrapper-процессами, не мешает чужому прямому cargo; команда должна соблюдать single-owner правило.

Это **не жёсткая дисковая квота** и не watchdog: отдельная сборка может превысить 12 GiB или заполнить диск до завершения. Для твёрдой гарантии нужен отдельный ограниченный том/CI filesystem quota. Пока обход дерева синхронный; при десятках тысяч файлов он может занимать время. Не ускорять отчёт пропуском файлов без явного указания неполного результата.

## Профили

- Dev/test: без оптимизации собственного кода, line-table debug, incremental false — экономия диска ценой повторной компиляции.
- Dependency debug отключён. Не включаем глобально opt-level 3: пока нечего профилировать; будущие Rapier/glam overrides только после измерения.
- Release: thin LTO, line-table symbols сохранены, без strip. На этапе packaging symbols сохранять отдельно от пользовательского бинарника и связать с build ID. Windows dev-packager умеет optional symbols в отдельной подпапке; полноценный release symbols service/публикация ещё не реализованы.
- Полный debuginfo можно временно включить только для конкретной диагностики отдельным согласованным изменением; после измерить/убрать дополнительные artifacts. Не плодить custom profiles.

## Безопасное обслуживание

1. Сначала report, абсолютный путь target, активные builds, отсутствие junction/symlink. Согласовать остановку с агентами.
2. Если разрешена локальная очистка build cache, адресно очистить **существующие** package names, например `cargo clean -p luxury-core -p luxury-headless`. Cargo package clean может затронуть связанные artifacts; сохранение всех внешних crates не гарантировать.
3. Снова report. Если превышение осталось — остановиться. Полный `cargo clean` только как явно разрешённая операция; не запускать одновременно с build и не менять target-dir для неё.
4. Не удалять вручную `deps`, fingerprint или incremental по mtime; не устанавливать cargo-sweep/nightly/mold/lld автоматически. Проверять поддержку команд в закреплённой версии перед применением.
5. `.cargo`, `.rustup`, sccache и caches других репозиториев не входят в разрешённую локальную очистку. Исходники и Cargo.lock не являются build artifacts.

По просьбе пользователя контроль выполняется после каждой сборки, но **полная очистка после каждой сборки намеренно не включена**: она делает каждую итерацию cold build. Лимит и безопасная остановка лучше безусловного удаления.

## Будущие кэши контента (план)

| Каталог | Предлагаемый предел | Политика |
|---|---|---|
| `.luxury/cache` | warning 4 GiB / stop 8 GiB | Только производные cook/import, entries по manifest/hash; LRU eviction только когда данные не используются |
| `.luxury/captures` | 512 MiB aggregate | Opt-in captures, per-artifact limits и retention; не источник пользовательских данных |
| `.luxury/logs` | 128 MiB aggregate | Ротация, redaction, bounded records |
| `dist` и release symbols | Ручной учёт | Не удалять релизные evidence/символы молча; retention согласовать до CI публикации |

Эти каталоги/политики **ещё не реализованы**. Runtime должен проверять свободное место для staging+backup и корректно обрабатывать disk-full даже после precheck.

## CI

[ci.yml](../../.github/workflows/ci.yml) задаёт Windows/Linux headless jobs с точным toolchain, fmt/check/clippy/tests/headless smoke, release player link без display, wrapper negative tests, cache report и Markdown links check. `target` cache не сохраняется между CI jobs: меньше риска старых огромных artifacts. Инструменты устанавливаются только на изолированном CI runner; локально ничего не устанавливается.

Workflow пока не исполнялся на удалённом CI. До публикации закрепить action revisions по проверенным commit SHA согласно supply-chain policy. Сейчас используются version tags. CI без display/GPU не доказывает rendering/editor compatibility; для M1 нужны отдельные реальные GPU smoke обеих ОС.
