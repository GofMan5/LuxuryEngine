# Стек, версии и источники

## Что закреплено сейчас

- Rust/Cargo 1.99.0, edition 2024: версия найдена и проверена на локальной Windows-машине 2026-11-16. Это baseline проекта, не заявление о latest stable.
- M1 surface spike: `wgpu =29.0.4`, `winit =0.30.13`, `pollster =0.4.0`; точные транзитивные версии — Cargo.lock. Выбраны доступные локально версии, не объявляются latest.
- wgpu: MIT OR Apache-2.0, MSRV 1.87, features `std,vulkan,dx12,wgsl`, default features выключены (нет Metal/WebGL/WebGPU; M2 включил WGSL frontend для встроенного sprite shader). winit: Apache-2.0, MSRV 1.70, features `rwh_06,x11,wayland,wayland-dlopen`; оба используют raw-window-handle 0.6. pollster: MIT OR Apache-2.0, declared MSRV отсутствует, совместимость проверяется текущим toolchain. Pollster блокирует только native GPU init, не является игровым scheduler.
- Проверены manifests и API именно закэшированных source packages; Context7 использован как поиск, его текущие snippets могут относиться к wgpu 30 и не заменяют исходники 29. egui ещё не добавлен, его будущую совместимость не утверждаем.
- M2 authoring document slice: `serde =1.0.229` (derive,std; MSRV1.56), `serde_json =1.0.154` (std,float_roundtrip; MSRV1.71), `uuid =1.23.1` (std,serde; MSRV1.85; RNG/v4 тогда не были включены). Все MIT OR Apache-2.0, manifests проверены в cached sources. UUID загружаются/сохраняются; генерация новых authoring IDs пока не нужна. M2-06 включил `v4` только в `luxury-mcp` для session/cursor tokens, не для scene IDs. JSON parse directly into closed structs (unknown/duplicate fields reject), default recursion limit включён; arbitrary_precision/unbounded_depth не включены. Dependency resolution offline, без download.
- M2-02: `image =0.25.10` (MIT OR Apache-2.0, MSRV1.88, default features=false, только png; без rayon/прочих codecs) и `glam =0.30.10` (MIT OR Apache-2.0, MSRV1.68.2, default std, без fast-math). PNG decoder limits best-effort по allocations, retained RGBA strict<=64MiB; исходники pinned API/limits проверены. `wgpu` features дополнились `wgsl` для compile-time embedded shader; файлы shader из проекта не исполняются. `pollster` также dev-dependency render для opt-in GPU pixel test. Core по-прежнему только std.
- M2-04 owner coordination без новой dependency: std File::try_lock/TryLockError (stable1.89), Windows OpenOptionsExt. API сверены с [Rust1.99 File](https://doc.rust-lang.org/1.99.0/std/fs/struct.File.html#method.try_lock), [TryLockError](https://doc.rust-lang.org/1.99.0/std/fs/enum.TryLockError.html) и [OpenOptionsExt](https://doc.rust-lang.org/1.99.0/std/os/windows/fs/trait.OpenOptionsExt.html), после Context7 lookup. Windows process tests проверяют actual compiler/runtime, не только docs.
- Headless core по-прежнему использует только std. Весь workspace теперь включает native GPU dependencies, но unit tests не требуют дисплея.
- M3-01 runtime: `hecs =0.11.2` добавлен production dependency в `luxury-runtime` (`default-features=false`, features `["std"]`; MIT OR Apache-2.0, declared MSRV 1.81), плюс уже закреплённый `glam 0.30.10`. M3-02 добавил path-зависимость `luxury-core` для `FixedClock`; новых external packages это не даёт (core уже был в workspace). Прямой API ограничен stable UUID projection/borrowed views/CPU tick; `hecs::World` не публикуется. `Cargo.lock` **310 entries = 303 external + 7 local** (было 307/301 external + 6 local): +1 новая local crate `luxury-runtime`, +2 external (`hecs`, `spin 0.12.3`; `foldhash 0.2.0` и `hashbrown 0.17.1` уже присутствовали). `cargo check/test/clippy -p luxury-runtime` и process test `--runtime-smoke` прошли на Rust/Cargo 1.99.0. `unsafe` в коде проекта по-прежнему отсутствует; upstream hecs содержит platform unsafe, что не является его review.

## Capability filesystem dependency (добавлена M2-04, 2026-11-21)

`cap-std =4.0.3` + `cap-fs-ext =4.0.3` добавлены в `luxury-scene` (exact version pins) для handle-relative owner reads. Лицензия `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT`; default features: cap-std пустые, cap-fs-ext `std` включает cap-std. На момент этого изменения `Cargo.lock` зафиксировал 12 новых packages (было 267 external packages); после MCP-06 в lockfile 307 entries — **301 external package** (плюс 34 к MCP-срезу), все скачаны; check/test прошли на Rust/Cargo 1.99.0. Upstream manifest не содержит `rust-version`, поэтому MSRV не заявляется: проверен только текущий toolchain. [Published cap-std manifest](https://docs.rs/crate/cap-std/4.0.3/source/Cargo.toml), [cap-fs-ext manifest](https://docs.rs/crate/cap-fs-ext/4.0.3/source/Cargo.toml).

Проверено по локальным исходникам 4.0.3: Windows open использует `NtCreateFile` относительно retained directory handle; `follow(No)` добавляет `FILE_FLAG_OPEN_REPARSE_POINT`; доступны `Dir::from_std_file`, `Dir::open_with`, `DirExt::open_dir_nofollow`, `OpenOptionsFollowExt::follow`; directory handles внутри cap-std открываются без `FILE_SHARE_DELETE`. Собственный код ([capability.rs](../../crates/luxury-scene/src/capability.rs)) открывает каждый компонент nofollow и **дополнительно** отвергает Windows reparse attributes по открытому handle: cap-primitives `is_symlink` не считает junction symlink, поэтому junction проверяется атрибутом `0x400`, а не только типом. `unsafe` в коде проекта по-прежнему запрещён; upstream crates содержат platform unsafe, что не является его review.

Fetch выполнялся с `CARGO_HTTP_CHECK_REVOKE=false`: Windows schannel вернул `CRYPT_E_REVOCATION_OFFLINE` (сервер отзыва недоступен) для index.crates.io. Это отключало проверку отзыва TLS-сертификата только на время этих Cargo-вызовов; настройка **не** записана в repo config. Checksum packages фиксируется `Cargo.lock`, но риск MITM с отозванным сертификатом не устранён и остаётся supply-chain остатком. [Ограничения и остаточные unknowns](ADR.md).

## MCP SDK и runtime dependency (добавлена M2-06, 2026-11-21)

`luxury-mcp` использует exact pins: `rmcp =3.11.0` (`default-features=false`, features `server`,`transport-io`; Apache-2.0, declared MSRV 1.88), `tokio =1.54.1` (`rt-multi-thread`; MIT, MSRV 1.85), уже закреплённые `serde 1.0.229`, `serde_json 1.0.154`, `uuid 1.23.1` (`v4` включён для `session_id`/cursor tokens). Manifests и API проверены в cached source; `cargo check/test/clippy -p luxury-mcp` и process-level stdio tests прошли на Rust/Cargo 1.99.0. `Cargo.lock` теперь 307 entries: 6 local + **301 external**, +34 external относительно состояния до MCP. Транзитивные `schemars 1.2.3` (MIT, MSRV 1.74) и `pastey 0.2.3` (MIT OR Apache-2.0, MSRV 1.54) появились через rmcp; точный graph — lockfile.

`rmcp` предоставляет MCP framing/lifecycle/tools marshal, но **не** project sandbox, owner lock, response/request budgets, duplicate-key rejection или semantic validation. Protocol baseline `2025-11-25`; SDK поддерживает более новые версии, host намеренно ограничивает negotiation `V_2025_11_25`. License/version facts относятся к закэшированному release 3.11.0, не к latest. Новый SDK/release/protocol требует отдельного ADR и [interoperability tests](../mcp/SPEC.md). [ADR-016](ADR.md), [MCP SPEC](../mcp/SPEC.md).

## Выбор по этапам

| Слой | Предпочтение | Gate перед добавлением |
|---|---|---|
| Окно и ввод | winit | Event lifecycle, DPI/minimize, Windows/Linux build, совместимость raw-window-handle с wgpu |
| GPU | wgpu + WGSL | Adapter fallback, capabilities, errors, реальные Windows/Linux smoke |
| Математика | glam | GPU buffer layout/alignment, matrix/depth conventions |
| ECS | hecs (выбран ADR-017); bevy_ecs отклонён | Не подключать весь Bevy; headless query/schedule/serialization spike; сравнить compile footprint. `hecs 0.11.2` добавлен в M3-01; `bevy_ecs` не добавлять без нового ADR |
| UI редактора | egui baseline; GPUI-CE кандидат | [Ограниченный M4 spike](ADR.md): viewport/GPU interop, event ownership, focus/IME/DPI/accessibility, Windows/Linux, footprint; пока ни один toolkit не подключён |
| Сцены | serde + serde_json | Versioning, bounded decode, duplicate IDs, unknown component policy |
| Texture/model import | image, gltf | Только нужные codecs/features; external URI policy; decoded-size limits |
| Physics | rapier2d, rapier3d | Отдельные features, thread/transform ownership, shape scaling, license |
| Audio | kira | `kira =0.12.6` (`default-features=false`, `features=["cpal"]`; `MIT OR Apache-2.0`, `cpal 0.18.2` Apache-2.0 / MSRV 1.85) добавлена в `luxury-player` (M3-09). Проверяет device fallback/mock без audio codecs/symphonia. Codec licensing/streaming при добавлении asset-аудио |
| Diagnostics | tracing + bounded subscriber | stderr/log files, redaction, bounded retention |
| Scripting | mlua с Lua 5.4, кандидат | M6 quota/error/hot-reload spike; не выполнять untrusted код без process sandbox |
| MCP | официальный rmcp SDK | Реализовано: exact `rmcp 3.11.0`, protocol negotiation 2025-11-25, закрытые schema, process stdio test; mutations/editor host ещё не добавлены |
| Runtime text/UI | Решение M5 | Unicode shaping, fallback, keyboard/gamepad focus, локализация; не путать egui editor и HUD |
| IDs/hashes | uuid и hash crate, если нужны | Stable GUID vs content hash, format persistence; stdlib hash не persistent identity |

## Как добавлять dependency

1. Проверить upstream docs/release и license реальной выбранной версии, maintenance, MSRV, transitive native libs/build scripts.
2. Выбрать минимальные features; оформить совместимую группу wgpu/winit/egui одним изменением. Политика семвер-диапазона в manifest, точное разрешение — lockfile.
3. Обновление lockfile/fetch — отдельная явная сетевая операция. Default wrapper offline; он не устанавливает ничего самостоятельно.
4. Запустить check/tests/clippy + smoke нужной платформы, измерить target и cold/warm времена.
5. Зафиксировать версию, features, licensing и известные ограничения в этой таблице. Не утверждать compatibility лишь на основании номера версии.
6. Перед релизом inventory зависимостей, advisory/license scan (выбранный и закреплённый инструмент), third-party notices и SBOM. Это gate M8, не выполненный аудит текущего плана.

## Windowless GPU verification path (2026-11-24)

`luxury_render::render_to_buffer(device, queue, FrameRequest)` ([offscreen.rs](../../crates/luxury-render/src/offscreen.rs)) renders a `SpriteScene` plus an optional `OverlayScene` on a real device into a readable RGBA8 buffer with no surface and no window, using `wgpu::Instance::new_without_display_handle()`. It is the GPU evidence path for CI and tests on a host where the desktop is in use, and it is what the three explicit GPU tests share: sprite pipeline pixels (M1-06), `scene3d_quads` perspective/paint order (M7-09), the player end-to-end authored-3D frame (M7-09), and the real 2D game frame (M3-11). Known issue: a rare `0xC0000005` on Vulkan when two GPU tests create `wgpu::Instance` concurrently in one process (1 of ~10 runs); gate runs use `--test-threads=1`. It does not cover present/swap chain/window behaviour. `wgpu =29.0.4` is a **dev-dependency** of `luxury-player` (same pinned version already in the closure) for the end-to-end test; production dependencies are unchanged. `luxury_runtime` re-exports `glam::Vec3` so hosts do not add `glam` directly.
## Editor UI evaluation (ADR-020, 2026-11-24)

`egui 0.31.1` (MIT OR Apache-2.0, MSRV 1.81) принят как редакторская UI-модель после headless spike в `examples/egui-spike`: immediate-mode `UiModel` → `UiAction` → `CommandGateway` (`Actor::Gui`), без прямых записей в сцену. Normal closure headless — **89 packages, без wgpu/winit/accesskit**; lockfile 339 → 350 (+10: egui, ecolor, emath, epaint, epaint_default_fonts, ab_glyph, ab_glyph_rasterizer, nohash-hasher, owned_ttf_parser, ttf-parser); debug rlib egui ≈17,9 МБ + epaint ≈6,9 МБ. `eframe 0.31.1`/`egui-wgpu 0.31.1`/`egui-winit 0.31.1` есть в кэше и компилируются offline в изолированном probe (36 с, 403 МБ target), но resolution выбирает `wgpu 24.0.5` — в workspace с pin `wgpu =29.0.4` **не принят** до проверки `egui-wgpu` на wgpu 29. `iced`/`slint` отсутствуют в кэше. Измерения и риски — в [ADR-020](ADR.md#adr-020--egui-0311-как-редакторский-ui-поверх-command-gateway-accepted-headless-spike-2026-11-24). Не добавлять egui в `luxury-player`/`luxury-render` без решения о viewport.
## ECS evaluation (ADR-017, 2026-11-21)

`hecs 0.11.2` выбран вместо baseline `bevy_ecs`; production dependency добавлена в M3-01 вместе с `luxury-runtime`. Exact facts from cached manifests: hecs — MIT OR Apache-2.0, declared MSRV 1.81, normal closure 4 packages; bevy_ecs 0.20.1 — MIT OR Apache-2.0, declared MSRV 1.95, normal closure 60 packages с выключенными default features. Измерены rlib/rmeta, compile и target delta в [ADR-017](ADR.md#adr-017--cpu-ecs-hecs-instead-of-bevy_ecs-accepted-2026-11-21). Временные dev-dependencies удалены после spike, `Cargo.lock` вернулся к **307 entries = 301 external + 6 local**; после M3-01 — **310 entries = 303 external + 7 local**. Build artifacts spike остались в общем `target/` (очистка не выполнялась). Fetch обоих candidates шёл с `CARGO_HTTP_CHECK_REVOKE=false` из-за уже известного schannel revocation-offline; это не меняет pinned checksums, но supply-chain риск отозванного TLS-сертификата остаётся. `bevy_ecs` не добавлять без нового ADR.

## Audio dependency (добавлена M3-09, 2026-11-21)

`kira =0.12.6` (`default-features=false`, `features=["cpal"]`) добавлена в `apps/player/Cargo.toml` для кратких generated 48 kHz mono cues (`Goal`, `Won`, `Lost`) и mute toggle. Проверено по cached manifests: `kira 0.12.6` — `MIT OR Apache-2.0`, edition 2024 (declared `rust-version` в manifest не указан, собирается на Rust 1.99.0), без `symphonia`/аудиокодеков; транзитивно тянет `cpal 0.18.2` (`Apache-2.0`, declared MSRV 1.85) и ещё 17 audio/platform packages (`Cargo.lock` вырос с 310 до **329 entries** = 322 external + 7 local, +19 external). Offline fetch на Windows выполнялся с `CARGO_HTTP_CHECK_REVOKE=false` из-за уже известного schannel `CRYPT_E_REVOCATION_OFFLINE`. Unit tests `luxury-player` используют `kira::backend::mock::MockBackend` (без audio hardware); реальный WASAPI/audio device output и Linux ALSA/PipeWire не проверялись.

## Источники

Проверены веб-чтением 2026-11-16:

- [Cargo profiles](https://doc.rust-lang.org/cargo/reference/profiles.html): line-tables-only, incremental, package overrides, release symbols. Opt-level и disk saving — компромисс, не гарантированный множитель.
- [Cargo config](https://doc.rust-lang.org/cargo/reference/config.html): target-dir/build-dir и environment overrides.
- [Cargo через Context7](https://context7.com/api/v2/context?libraryId=%2Frust-lang%2Fcargo&query=workspace%20profiles%20incremental%20debug%20target%20directory%20cargo%20clean&type=txt): поиск соответствующих upstream разделов, не замена pinned compiler tests.
- [wgpu](https://wgpu.rs/): portability layer и поддерживаемые API; доступность backend не доказывает поддержку всех GPU/OS.

Ссылки для обязательного исследования на соответствующем этапе (в этой задаче API всех этих библиотек не аудировался):

- [winit](https://docs.rs/winit/), [glam](https://docs.rs/glam/), [hecs](https://docs.rs/hecs/). `bevy_ecs` проверен в spike и отклонён ADR-017; ссылка сохранена для истории.
- [egui](https://github.com/emilk/egui), [Rapier](https://rapier.rs/), [Kira](https://docs.rs/kira/).
- [serde](https://serde.rs/), [glTF specification](https://registry.khronos.org/glTF/), [mlua](https://github.com/mlua-rs/mlua).
- [MCP specification](https://modelcontextprotocol.io/specification/), [официальный Rust SDK](https://github.com/modelcontextprotocol/rust-sdk).

MCP version baseline и проверенные источники детальнее в [SPEC](../mcp/SPEC.md). До имплементации пересмотреть baseline совместно с версиями клиентов; «последний протокол» и «самый новый SDK» не заменяют interoperability test.
