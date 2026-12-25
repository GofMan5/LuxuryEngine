# Реестр архитектурных решений

Решения приняты для планирования 0.x 2026-11-16. «Принято» не означает «реализовано». При пересмотре сохранять старое решение с причиной и ссылкой на замену.

| ID | Решение | Почему / цена | Когда пересмотреть |
|---|---|---|---|
| ADR-001 | Rust stable, Cargo workspace, edition 2024 | Безопасность памяти и tooling; borrow discipline и compile time требуют внимания. Rust не исключает leaks/deadlocks. | Требование конкретного SDK решать узким FFI, не переписыванием ядра |
| ADR-002 | 2D first playable, 3D обязательный до 1.0 | Ранний законченный цикл ловит проблемы editor/assets; 3D нельзя откладывать за 1.0 | **Superseded ADR-023 (2026-12-07):** владелец переориентировал 1.0 на 3D-only; 2D отложен за пределы 1.0 |
| ADR-003 | Windows-first, Linux в CI и релизе | Ограниченный support matrix; macOS/web/mobile не бесплатны | **Superseded ADR-022 (2026-12-07):** пользователь явно сузил целевую платформу 1.0 до Windows x64 |
| ADR-004 | wgpu + WGSL, без собственного RHI | Не пишем Vulkan/Metal/DX12 обёртки повторно; ограничения возможностей wgpu принимаем | Только измеренный blocker конкретного рендера |
| ADR-005 | bevy_ecs без полного Bevy, glam без своей math library | Готовые queries/scheduling; цена — размер зависимости и привязка к API. **Superseded ADR-017 (2026-11-21):** M2 spike сравнил `hecs 0.11.2` и `bevy_ecs 0.20.1`; выбран hecs по dependency/MSRV/rlib footprint, bevy_ecs отклонён. | M2 spike выполнен; пересмотр ECS-выбора — отдельный ADR |
| ADR-006 | Headless core, runtime отдельно от editor/MCP | Тесты без GPU и меньший ship binary | Не отменять; тестировать dependency graph |
| ADR-007 | Stable document IDs, transient ECS IDs | Undo/save/MCP не зависят от ECS allocator | Формат GUID и registry закрепить в M2 |
| ADR-008 | Общий command gateway, single writer, optimistic revisions | Нет расхождения GUI/MCP и потерь при retry; нужен explicit conflict UX | Collaborative editing позже отдельным ADR |
| ADR-009 | MCP stdio opt-in, read-only grants по умолчанию | Локальное подключение без удалённой attack surface; host owns project | Remote transport только после auth/origin/TLS/security review |
| ADR-010 | JSON authoring + versioned cooked data | Diff/recovery человеку, быстрые runtime данные; две схемы | Binary format выбирать по измерениям, не писать свой codec без нужды |
| ADR-011 | Готовые Rapier/Kira; egui только editor | Экономим годы; физика 2D/3D и runtime UI остаются отдельными integrations | Если лицензия/platform/API blocker подтверждён spike |
| ADR-012 | Rust gameplay сначала, Lua 5.4/mlua кандидат | Быстрая итерация без своего языка; появляется security/state migration ответственность | Решено ADR-019 (2026-11-24): отложить Lua, gameplay на Rust; пересмотр по триггерам |
| ADR-013 | Line-table debug, incremental off, 8/12 GiB cache policy | Меньше диск ценой более долгих повторных сборок; thresholds не OS quota | По измеренным cold/warm timings и размерам, отдельным изменением |
| ADR-014 | Release gate = две игры + внешний пользователь | Количество подсистем не доказывает product readiness | Не ослаблять ради красивой демки |
| ADR-016 | `rmcp 3.11.0` + MCP 2025-11-25 для read-only stdio host | Официальный Rust SDK даёт framing/lifecycle/tools; pinned exact version и version negotiation уже проверены сборкой | При смене SDK, protocol baseline или появлении write transport — отдельный ADR |
| ADR-017 | `hecs 0.11.2` как CPU ECS; `glam` остаётся math | Минимальный normal dependency closure (4 packages) и MSRV 1.81 против 60 packages/MSRV 1.95 у bevy_ecs; explicit ordered tick systems достаточны сейчас. Нет встроенного schedule/parallel/change detection. | Появление требования параллельных систем/change detection, смена API или лицензии hecs |
| ADR-018 | `kira =0.12.6` (`cpal`, без symphonia) для generated game audio cues | Встроенный mock backend и non-fatal device fallback без собственной audio-нити/FFI; минимальные features (`cpal` 0.18.2) без аудиокодеков | При добавлении asset audio/music decoding (`ogg`/`wav`) или замене backend — отдельный ADR |
| ADR-019 | Scripting: отложить Lua 5.4/`mlua`, gameplay остаётся на Rust | Hot-reload без пересборки; цена — VM, sandbox, quotas, state migration; `mlua` отсутствует offline | Decided 2026-11-24; пересмотр по триггерам (≥3 часто меняемых механик, моддинг, доступный spike) |
| ADR-020 | `egui 0.35.0` (+ `egui-wgpu`/`egui-winit 0.35.0`) как редакторский UI, UI → только через `CommandGateway` | Immediate-mode UI-цикл проверяется на CPU без окна и рисуется через `render_with_overlay`/`render_3d_with_overlay` на едином `wgpu 29`/`winit 0.30` | Accepted 2026-11-24, обновлён 2026-12-07; пересмотр при промоушене в `apps/editor` или смене UI-библиотеки |
| ADR-021 | Отложить gamepad (`gilrs`) в 1.0; keyboard-only + remapping как baseline | `gilrs` отсутствует offline и нет аппаратного стенда; нельзя добавлять самодельный HID/FFI при `unsafe_code = "forbid"` | При появлении проектного требования и стенда — аудит `gilrs` в отдельном lockfile-изменении |
| ADR-022 | Windows x64 only для 1.0 (отказ от Linux-гейта) | Прямое решение владельца: фокус только на Windows x64 (DX12/Vulkan); убирает блокировку M1/M2/M7/M8 на Linux-раннере и Linux `ProjectOwner` | Только при явном запросе владельца на возврат Linux после/до 1.0 |
| ADR-023 | 3D-only для 1.0 (2D отложен после 1.0, `Vulkan > DX12`) | Прямое решение владельца: сфокусировать 1.0 на 3D-движке, редакторе (glTF+PBR+shadows) и 3D standalone; существующий 2D-код/тесты не удаляются без нужды, но 2D-гейт откладывается после 1.0 | Только при явном решении владельца вернуть обязательный 2D-гейт в 1.0 |

## ADR-015 — M2-01 document boundary (accepted 2026-11-16)

Сначала typed authoring DTO и read-only loader, не ECS и не generic reflection. serde/serde_json вместо своего JSON parser; uuid crate вместо custom GUID codec; closed schema отвергает неизвестные компоненты без потери данных. Лимиты и совместимость — [project format](../dev/PROJECT_FORMAT.md). Scope ограничен quiescent local project: no security sandbox, owner lock/handle-relative IO до MCP обязателен. ECS интеграция и измерения ADR-005 остаются следующим этапом; DTO не претендует на runtime World. Проверка: round-trip, graph/числа/пути/размеры и child-process headless CLI без GPU. Пересмотр: появление новых зарегистрированных компонентов потребует schema migration.

## UI candidate note — GPUI-CE (proposed, 2026-11-16)

Идея пользователя: оценить GPUI-CE для editor UI/UX. **Не принято как замена egui и не добавлено в Cargo.** Проверены текущие upstream [README](https://github.com/gpui-ce/gpui-ce), [manifest](https://github.com/gpui-ce/gpui-ce/blob/main/crates/gpui/Cargo.toml), [workspace](https://github.com/gpui-ce/gpui-ce/blob/main/Cargo.toml): main заявляет gpui-ce0.4.0, Apache-2.0, Rust1.95, wgpu29.0.3 semver range, custom-gpu/wgpu-surfaces opt-in. Это наблюдения moving main, не проверенная released dependency или доказанная совместимость. Важная конкретная оговорка: upstream [custom_gpu example](https://github.com/gpui-ce/gpui-ce/blob/main/crates/gpui_wgpu/examples/custom_gpu.rs) явно excludes Windows в cfg и печатает supported Linux/FreeBSD/macOS/WASM only. Наличие feature не означает готовый Windows viewport; это отдельный gate/blocker исследования, не доказательство невозможности interop вообще.

Плюсы кандидата: retained/hybrid view state, styling/layout/transitions, virtualized lists, actions/keybinds; подходит для polished hierarchy/inspector/assets/console. Риски: свой app/window/event-loop ownership вместо прямого winit loop, viewport GPU device/texture/fence sharing, version/feature unification, текст/IME/accessibility/DPI на обеих ОС, dependency/build footprint. Наличие AccessKit/features не заменяет UX/accessibility acceptance.

Перед решением M4: один ограниченный spike «hierarchy + transform inspector + live engine viewport»: один GPU device/queue или подтверждённый bounded interop без CPU readback per frame; input capture/focus, resize/DPI/minimize, IME, keyboard path, renderer errors, Windows/Linux; измерить compile/target footprint и frame time относительно egui. Только по результату заменить ADR-011/roadmap. UI commands через тот же engine gateway, GUI toolkit не проникает в core/scene/render. Runtime game HUD/menu — отдельный M5 выбор, не автоматически GPUI-CE. M2/3 не задерживать speculative UI rewrite.

## Filesystem decision — cap-std capability (accepted, 2026-11-21)

Принято для read-only owner boundary: `cap-std =4.0.3` + `cap-fs-ext =4.0.3` (exact pins) в `luxury-scene`. [Capability loader](../../crates/luxury-scene/src/capability.rs) принимает retained root handle через `Dir::from_std_file`, открывает sentinel `open_owner_lock` и все project documents/asset metadata относительно **того же** private `Dir`. Каждый промежуточный компонент открывается `open_dir_nofollow` и проверяется по reparse attributes **открытого handle**; final open — read-only с `follow(No)` и той же проверкой. Это устраняет path re-resolution после захвата lock и junction-следование, которое пропускает std `is_symlink`; path pre-stat больше не является authority для owner reads. Root handle по-прежнему без `FILE_SHARE_DELETE`.

Проверка: unit tests loader через ambient fixture, traversal/absolute/missing components, Windows junction intermediate/final без записи в target; existing process contention/alias/crash/sentinel-shape tests и junction sentinel test проходят. Exact package graph/license/features/build — [DEPENDENCIES](DEPENDENCIES.md). Это готовая библиотека вместо своего unsafe/OS filesystem framework.

Не решено и не заявляется: начальный ambient root selection/verified volume/file identity, hardlinks, изменение bytes уже открытого файла и согласованность нескольких документов, mapped-network-FS classification, hostile same-account writer и immutable snapshot. Capability containment — не process sandbox. `follow(No)` проверяет symlink по std-типу, поэтому junction закрывается только нашей attribute-проверкой. Linux runtime не проверялся; публичный cap MetadataExt dev/ino/nlink (ReFS 128-bit vs u64) не используется и identity не подтверждает. [SECURITY §4](../mcp/SECURITY.md) остаётся gate для MCP host: staging/write path, grants и session semantics нужно доказать отдельно. Пересмотр — при добавлении write path или MCP host, либо если Windows/upstream поведение изменится.

## ADR-016 — rmcp и read-only MCP stdio (accepted, 2026-11-21)

Принято: официальный Rust SDK `rmcp =3.11.0` с `default-features=false`, features `server` и `transport-io`, protocol baseline MCP 2025-11-25. [SPEC](../mcp/SPEC.md) уже фиксировал baseline; реализация подтвердила закэшированный manifest/API и собралась на Rust/Cargo 1.99.0. `supported_protocol_versions` сужен до `V_2025_11_25`, чтобы host не соглашался на более новую/неизвестную версию: SDK по спецификации отвечает fallback `2025-11-25`, а client обязан отключиться, если не поддерживает baseline. Framing, JSON-RPC dispatch, lifecycle и tools marshalling делегированы SDK; свой протокол не пишется. License Apache-2.0, declared MSRV 1.88 проверены по cached source и отражены в [DEPENDENCIES](DEPENDENCIES.md).

Границы: host публикует только `host.info`, `scene.list`, `entity.get`; `ProjectOwner` удерживается весь lifetime; `SceneSnapshot` immutable; response budget проверяется по фактически сериализованному `CallToolResult`; cursor registry bounded и one-shot. Write tools не добавлены, grants ограничены `project.read`, editor host отсутствует. `rmcp` не обеспечивает project sandbox, byte budgets, duplicate-key rejection, semantic validation или OS owner lock — это host обязанности. Проверка: unit tests и process-level stdio test с реальным initialize/list/call, wrong session/limit/cursor/oversized-result negatives и exit 0 на EOF. Пересмотр: при добавлении mutations/editor host, смене SDK или protocol baseline, либо если client interoperability test покажет несовместимость.

## ADR-017 — CPU ECS: hecs instead of bevy_ecs (accepted 2026-11-21)

**Проблема.** ADR-005 требовал до добавления ECS измерить compile size и простоту `bevy_ecs` против альтернативы. Нужен готовый ECS для CPU runtime, но не полный Bevy framework и не собственный ECS.

**Ограничения.** Windows CPU-only проверка; никаких GPU/окон; один workspace `target/`; Rust/Cargo 1.99.0; edition 2024; `unsafe` запрещён; persistent scene IDs не должны зависеть от ECS Entity; ECS не входит в `luxury-core`.

**Кандидаты (exact, cached registry).** `hecs 0.11.2` — MIT OR Apache-2.0, declared MSRV 1.81; normal closure 4 packages: `hecs`, `foldhash 0.2.0`, `hashbrown 0.17.1`, `spin 0.12.3`; `libhecs` rlib 4 139 426 B, rmeta 1 986 352 B. `bevy_ecs 0.20.1` — MIT OR Apache-2.0, declared MSRV 1.95; normal closure 60 packages с `default-features=false, features=["std"]` (без reflect/async/backtrace defaults); `libbevy_ecs` rlib 37 775 902 B, rmeta 18 403 776 B.

**Spike.** Одинаковая нагрузка: 10 000 entities с `Position`/`Velocity`, 60 тиков, мутация через query, сумма позиций. Оба варианта дали одинаковый результат. Test profile: compile 29.86 s, весь `cargo test` 31.1 s, target вырос на 233 432 502 B; оба кандидата собирались в одном прогоне, поэтому отдельные cold/warm timings не заявляются. С `Cargo.lock` 307 → 348 packages на время spike; после удаления dev-dependencies lock вернулся к **307**. Production dependency добавлена в M3-01 (2026-11-21): `hecs =0.11.2` в `luxury-runtime`, lock **310 entries = 303 external + 7 local**; `bevy_ecs` остаётся отклонённым.

**Решение.** Выбран `hecs 0.11.2` с `default-features=false, features=["std"]` для будущего `luxury-runtime`. Явный порядок систем тика достаточен для 2D runtime; планировщик, parallel queries и change detection сейчас не требуются. `bevy_ecs` отклонён: 60-пакетный closure, rlib почти в 9 раз больше, MSRV 1.95 и reflect/async-инфраструктура не дают выигрыша для заявленного среза. `glam` остаётся math-библиотекой; свой ECS не пишется.

**Последствия и риски.** hecs не даёт schedule, change detection, параллельного executor и встроенной иерархии; порядок систем, parent/child и world-transform propagation остаются ответственностью runtime и должны быть явно протестированы. hecs `Entity` — transient handle с generation semantics; persistent UUID хранится отдельным компонентом/индексом и не сериализуется как ECS Entity. Порядок обхода query не является стабильным render order: painter order должен задаваться отдельным устойчивым ключом. Spike test и dev-dependencies удалены; остаются build artifacts в общем `target/`, очистка не выполнялась без отдельного разрешения.

**Проверка.** `cargo tree -p hecs@0.11.2 --prefix none`, `cargo tree -p bevy_ecs@0.20.1 --prefix none`, `cargo test -p luxury-scene --test ecs_spike` (PASS, затем файл удалён), факты manifests/MSRV/license из cached registry. **Не проверены:** Linux, release-профиль, многопоточный доступ, длительная производительность, other ECS features.

**Пересмотр.** Если M3/M4 потребуют параллельного scheduler/change detection или hecs перестанет удовлетворять API/MSRV/license — новый ADR, не тихая замена. Exact version и dependency delta зафиксированы в [DEPENDENCIES](DEPENDENCIES.md); `bevy_ecs` не добавлять в production без нового ADR.

## ADR-019 — Scripting: отложить Lua, gameplay остаётся на Rust (decided 2026-11-24)

**Проблема.** ADR-012 и ROADMAP M6 требовали решить: Rust-only или Lua 5.4 через `mlua` для gameplay. Критерий — подтверждённая польза скриптов либо осознанное решение не включать их. Lua не добавлять без необходимости.

**Ограничения.** Окружение offline: в локальном registry **нет** `mlua`, `rhai`, `piccolo` (проверено 2026-11-24 повторным листингом), MSVC `cl.exe` не в PATH (нативная сборка Lua невозможна). `wasmtime 46.0.2` присутствует как `.crate`-архив, не является зависимостью проекта и не распакован. Следовательно, **прямой spike Lua выполнен быть не мог**; сравнение ниже — измеренный Rust-only против известных свойств Lua, а не измерение обеих сторон. Это ограничение зафиксировано, а не замаскировано.

**Что измерено (Rust-only, реальная механика).** Внесено настоящее правило, которого не было — **спринт**: `Gameplay.sprint_multiplier` (additive, `#[serde(default = 1.0)]`), валидация `[1,10]` при загрузке, `MoveInput.sprint`, умножение в `RuntimeWorld::step`, `set_sprint_multiplier`. То самое «подкрутить правило скриптом».

| Метрика | Значение | Комментарий |
|---|---|---|
| Мест, которые компилятор заставил посетить | **7** constructors `Gameplay` + 1 struct | В Lua это 7 молчальных `nil` → runtime-ошибка в игре |
| Типовая опечатка (`sprnt`) | **1,23 с**, 15 строк / 634 Б, hint «similar name exists» | Lua: `nil` index → panic в первом тике |
| Полная итерация правила → зелёный тест (`-p luxury-runtime --lib`) | **3,89 с** warm, 25 тестов за 0,06 с | Базовая линия до изменения: 4,65 с / 24 теста |
| `check -p luxury-runtime` warm | 2,3 с | |
| Footprint | test binary 2,18 МБ; player 19 МБ (debug) | Без Lua VM в поставке |
| Добавлено кода | ~70 строк + 2 теста (механика + документ) | Включая валидацию и migration-default |

**Кандидаты.**
1. **Rust-only** (текущее): правила — типизированные функции над `RuntimeWorld`, данные — в сцене с валидацией. Диагностика на этапе компиляции; итерация ≈4 с на crate; нулевой footprint; stale handles невозможны по типам (UUID-адресация + `Result`).
2. **Lua 5.4/`mlua`**: выигрыш в hot-reload и «подкрутке без пересборки»; цена — нативная зависимость (C toolchain, ~1–2 МБ VM в поставке), sandbox (`os`/`io`/`require`/debug обязаны быть закрыты), quotas исполнения/памяти, stale handle semantics при удалении сущности, state migration при изменении схемы, отдельный тестовый путь. Ни одна из этих работ не измерена здесь.
3. **WASM (`wasmtime`)**: sandbox сильнее, но footprint/compile time кратно выше и для одной 2D-механики не обоснован; не рассматривается дальше в прототипе.

**Решение.** **Отложить.** Gameplay 2D-примера остаётся на Rust. Lua/`mlua` в 1.0 не включается **до появления конкретной механики, где hot-reload окупает** перечисленные стоимости. Это осознанное решение по ROADMAP M6 («подтверждённая польза либо решение не включать»), а не «потом сделаем»: cargo-cult-добавление VM ради «как у больших» запрещено правилами проекта.

**Последствия.** Изменение правила требует пересборки crate (≈4 с warm, ≈2 мин cold всего workspace) — приемлемо для прототипа и одного разработчика. Конструкторы структур растут с полями — компилятор делает это видимым, это **плюс**, а не стоимость. Формат сцены расширяется только additive-полями с `serde(default)` и migration note; изменение правил — через ADR, если оно ломает сохранения.

**Проверка.** `sprint_scales_controller_speed_only_while_held` (механика: 1.5 м ходьба / 3.0 м спринт / возврат к 1.5 м / множитель по умолчанию 1 / невалидные значения отклонены), `sprint_multiplier_is_additive_and_validated` (старый JSON без поля → 1.0; round trip; диагностике имя поля). Замеры — команды в тексте, Windows CPU. **Не проверено:** Lua runtime/footprint/sandbox (offline), hot-reload в любом виде, поведение на release-профиле, Linux.

**Пересмотр.** Триггеры: (а) появляется ≥3 механик, которые геймдизайнер меняет чаще, чем раз в итерацию без пересборки; (б) требуется моддинг пользователями; (в) `mlua` доступен и spike показывает приемлемый sandbox/quotas на реальной механике. Тогда — новый ADR с измерением обеих сторон; до этого Lua не добавлять.

## ADR-020 — egui 0.31.1 как редакторский UI поверх command gateway (accepted, headless spike 2026-11-24)

**Проблема.** ROADMAP M4 требует editor hierarchy/inspector/transform editing/undo. Кандидат из плана — `egui`. Раунд 36 записал UI spike как «blocked offline», опираясь на отсутствие распакованных `src/`; раунд 37 перепроверил **кэш `.crate`-архивов**: `egui`/`egui-wgpu`/`egui-winit`/`eframe 0.31.1` присутствуют, изолированный probe-resolve прошёл offline. Блокер был ошибкой наблюдения, а не фактом окружения — это зафиксировано, чтобы не повторять вывод по неполным данным.

**Ограничения.** Windows, offline (`--offline`), один `target/`, `unsafe` запрещён, desktop занят пользователем (Computer Use запрещён) → **никаких окон/GPU** в этом spike; `egui` должен работать headless (`Context::begin_pass/end_pass` на синтетическом `RawInput`). Проект уже на `wgpu 29.0.4` + `winit 0.30.13`; дублировать графические стеки нельзя.

**Кандидаты (exact, cached).** (1) `egui 0.31.1` + `epaint` (+ `default_fonts`) — MIT OR Apache-2.0, MSRV 1.81; **normal closure headless 89 packages, без wgpu/winit/accesskit**; lockfile 339 → 350 (+10: egui, ecolor, emath, epaint, epaint_default_fonts, ab_glyph (Apache-2.0), ab_glyph_rasterizer, nohash-hasher, owned_ttf_parser, ttf-parser). rlib: egui ≈17,9 МБ, epaint ≈6,9 МБ, ab_glyph ≈1,0 МБ (debug). (2) `eframe 0.31.1` (wgpu+default_fonts) — компилируется offline (probe 36 с, 0 warnings, isolated target 403 МБ), resolution выбирает `wgpu 24.0.5` при свободном lockfile; в workspace с pin `wgpu =29.0.4` конфликтует по major-версии, пока egui-wgpu не подтверждён на 29 — **не принят в spike**. (3) `iced`/`slint` — отсутствуют в кэше; не рассматривались.

**Spike (головной, без окна).** `examples/egui-spike` (`luxury-egui-spike`, bin, не production): `UiModel` рисует hierarchy (`selectable_label`) и inspector (`TextEdit` имени и translation), возвращает `UiAction`; host применяет действия **только** через `CommandGateway` как `Actor::Gui` (`Rename`, `SetTransform`, `Undo`), каждая — undoable batch с idempotency key. Тесты на реальном egui-layout (шрифты установлены, позиции из `TextShape.pos`): click-select → rename через Enter → gateway revision 1 → Undo-кнопка → имя восстановлено (revision 2); translation-поле → `SetTransform` (клик внутри цифры ставит caret, ввод **дописывает**: «0»→«50» — наблюдаемое поведение egui); нечисловой ввод не становится командой; без selection/во время play — ноль команд, а прямое действие в play → `PlayActive` от gateway. Compile spike в workspace: ~8 с warm; test 0,02 с.

**Решение.** Принять `egui 0.31.1` как UI-модель редактора: immediate-mode UI **не** каса­ется сцены, только gateway — тот же путь, что MCP (атомарность/undo/revision/idempotency/grants); редактор не становится «вторым движком». Spike-crate остаётся как `examples/egui-spike` до появления production editor crate; **не** добавлять в `luxury-player`/`luxury-render` до решения о viewport. `eframe`/`egui-wgpu` (окно) — отдельный spike, когда GPU-доступен и `egui-wgpu` проверен на `wgpu 29`.

**Последствия и риски.** Immediate-mode даёт лаг в один кадр (selection читается в начале кадра) — тесты это учитывают; Enter в `TextEdit` съедается полем и снимает фокус (`lost_focus` — сигнал коммита). Lockfile +10 пакетов, +~26 МБ debug rlib; окно/рендер egui на GPU, DPI/шрифты на реальном экране, Linux — **не проверены**. Готовность редактора по exit gate M4 (viewport, save/reopen UI, интерактивность) по-прежнему не заявляется.

**Проверка.** `cargo test --offline --locked -p luxury-egui-spike` (3 passed), `cargo clippy --workspace --all-targets -D warnings` (clean), `cargo tree -p luxury-egui-spike -e normal` (89, без wgpu/winit), факты manifests/MSRV/license из cached registry. **Не проверено:** eframe/окно, GPU, Linux, release-профиль, DPI.

**Дополнение (раунд 38).** Подтверждено по манифестам кэша: `egui-wgpu 0.31.1` требует `wgpu =24.0.0` (caret) — с pinned `wgpu =29.0.4` несовместим, поэтому окно редактора заблокировано не только GPU-доступом, но и версией; `eframe` не принимается до появления egui под wgpu 29 либо отдельного ADR на даунгрейд (не обоснован). `egui 0.31 TextEdit` не имеет Ctrl+A select-all (по `builder.rs`). UI save/reopen-цикл (`UiAction::Save` → `gateway.save` → drop → reopen) доказан headless на реальном проекте (M4-12). **Пересмотр.** Если viewport потребует рендер сцены внутри egui через `egui-wgpu` и он не поднимется на `wgpu 29` — ADR на обновление wgpu/egui или альтернативу; если `iced`/`slint` появятся в кэше и покажут меньший closure при равном UI-цикле — сравнение.

**Проверка кандидата (2026-11-26, не решение о миграции).** В отдельном разрешении зависимостей с Rust 1.99.0 зафиксированы `egui`, `egui-wgpu`, `egui-winit` версии `=0.35.0`, `wgpu =29.0.4` и `winit =0.30.13`. Оба адаптера объявляют MSRV 1.92. При `default-features=false` на адаптерах, X11/Wayland для input и DX12/Vulkan/WGSL для GPU команда `cargo tree --locked --target <triple> -e normal` показала ровно одну версию `wgpu` и `winit` для `x86_64-pc-windows-msvc` и `x86_64-unknown-linux-gnu`. Для контраста `egui-wgpu 0.36+` из проверенных релизов требует `wgpu ^30`. Источники: [реестр egui-wgpu](https://index.crates.io/eg/ui/egui-wgpu), [реестр egui-winit](https://index.crates.io/eg/ui/egui-winit), [интерфейс внешнего render pass](https://github.com/emilk/egui/blob/main/crates/egui-wgpu/src/renderer.rs). Не проверены общий lockfile workspace, компиляция адаптера в workspace, миграция UI-модели, объём сборки, одна рабочая пара device/queue и native smoke. Registry manifest `egui-wgpu 0.35.0` подтверждает `MIT OR Apache-2.0`, MSRV 1.92, `wgpu 29.0` с `std,wgsl` и optional `winit 0.30.13`; `default-features=false` не включает webgl/metal по умолчанию. Это не заменяет полный license inventory транзитивных зависимостей. Адаптер пока не включён, engine/pin не менялись. Следующий минимальный probe может создать `egui_wgpu::Renderer` на уже существующем `Renderer` device/format, вызвать `update_buffers` в текущий encoder и `render` в дополнительный pass; это соответствует upstream 0.35 API и не требует eframe/OpenGL/второго wgpu.

**Миграция spike на `egui 0.35.0` (2026-11-29).** [Cargo.toml](../../apps/editor/Cargo.toml) (бывш. `examples/egui-spike`) и `Cargo.lock` обновлены с `egui 0.31.1` до `egui 0.35.0` (офлайн, без `egui-wgpu`/`egui-winit`): в `UiModel` переход на `run_ui`, `Panel::left/right` и `max_passes = 1`. Наблюдаемое отличие 0.35: `last_click_pos` учитывает координаты double-click (прежний тест случайно использовал сброс через перенос клика при `time = 0.0`), а `TextEdit` теперь поддерживает `Ctrl+A` (`Modifiers::COMMAND + Key::A`, через `harness::select_all_type_and_commit`). Проверено: `cargo tree --offline --locked --workspace -e normal` подтверждает ровно одну версию `egui 0.35.0`, `wgpu 29.0.4` и `winit 0.30.13`; лицензии добавленных 0.35 зависимостей для `x86_64-pc-windows-msvc` проверены через `cargo metadata` (`MIT` / `Apache-2.0` / `Apache-2.0 OR GPL-2.0-only`, шрифты как раньше `OFL-1.1 AND Ubuntu-font-1.0`); `fmt`, `luxury-egui-spike` tests (5 unit + 2 CLI) и адресный `clippy` PASS. Оконные адаптеры `egui-wgpu`/`egui-winit 0.35.0` пока не добавлены в workspace и не запускались из-за близости `target` к stop-порогу 12 GiB (11,702 GiB).

## ADR-021 — Отложить gamepad (`gilrs`) в 1.0; keyboard-only + remapping как baseline (accepted 2026-11-29)

**Проблема.** [ACCESSIBILITY](../project/ACCESSIBILITY.md) и ROADMAP M5 требовали решить судьбу gamepad-навигации: подключить `gilrs` (или иной backend) либо оформить явное решение об отложении в ADR.

**Ограничения.** Окружение offline: `gilrs` отсутствует в `Cargo.lock` и локальном registry (проверено поиском по `Cargo.lock`), физический gamepad-стенд на Windows/Linux в текущей автономной сессии недоступен. Добавлять непроверенный собственный HID/XInput/evdev-парсер в `unsafe_code = "forbid"` workspace запрещено правилами [AGENTS](../../AGENTS.md).

**Варианты.**
1. **Отложить gamepad до пост-1.0 / доступного онлайн-аудита `gilrs` (выбрано).** Основной путь — keyboard-only (`Title` / `Pause` / `Settings` / `Restart`, видимый фокус `FOCUS_BORDER`, переназначение всех 9 действий через `KeyBindings` в `player.settings.json`, сброс зажатого ввода при `Focused(false)`).
2. **Подключать `gilrs` в слепую при появлении сети без аппаратного стенда.** Нарушает [QUALITY](../project/QUALITY.md): код без реального устройства/прогона на Windows/Linux не закрывает gate и добавляет транзитивный HID/udev closure.

**Решение.** Gamepad не входит в обязательный 1.0 baseline и явно маркируется как `не реализовано (ADR-021)` в [ACCESSIBILITY](../project/ACCESSIBILITY.md) и [QUALITY](../project/QUALITY.md).

**Последствия и проверка.** Все экраны и игровые циклы 2D/3D полностью управляются с клавиатуры без мыши (`menu.rs`, `movement.rs`, `settings.rs`, `hud_scaling_gpu.rs` на DX12/Vulkan). **Не проверено:** физический геймпад (Xbox/DualSense) и OS-диалоги горячего подключения.

**Пересмотр.** При появлении проектного требования на gamepad: аудит лицензии/MSRV/closure `gilrs` (или аналога) в отдельном lockfile-изменении и аппаратная проверка фокуса, deadzone и hot-plug на Windows.

## ADR-022 — Windows x64 only для 1.0; отказ от обязательного Linux-гейта (accepted 2026-12-07)

**Проблема.** Прежние планы ([ADR-003](#решения-принятые-для-планирования-0x-2026-11-16), [ROADMAP](../project/ROADMAP.md), [QUALITY](../project/QUALITY.md)) требовали обязательной поддержки и приёмки на Linux наравне с Windows, из-за чего M1, M2, M7 и M8 оставались заблокированными отсутствием Linux-стенда и реализации Linux `ProjectOwner`.

**Решение.** По явному решению владельца проекта целевой платформой версии 1.0 является **только Windows x64** (`DX12` и `Vulkan`). Поддержка Linux исключается из обязательных exit gates M1–M9; существующие Linux-скрипты и CI-шаги сохраняются как исторические/неблокирующие и не поддерживаются как gate 1.0.

**Последствия и проверка.** Все платформы/упаковки/DX12+Vulkan GPU-тесты и приёмка 1.0 ведутся на Windows x64. При появлении требования на Linux в будущем потребуется отдельный пересмотр этого ADR, реализация portable `ProjectOwner` для Linux и живая проверка Vulkan/audio на целевом дистрибутиве.

## ADR-023 — 3D-only 1.0; 2D отложить за пределы 1.0 (accepted 2026-12-07)

**Проблема.** Прежний план ([ADR-002](#решения-принятые-для-планирования-0x-2026-11-16), [ROADMAP](../project/ROADMAP.md), [QUALITY](../project/QUALITY.md)) требовал два обязательных игровых гейта к релизу 1.0 — отдельную завершённую 2D-игру (M3) и 3D-игру (M7), а также 2D+3D паритет в каждом новом срезе редактора и UX.

**Решение.** По явному решению владельца продукт переориентируется на **3D-движок для 1.0** на **Windows x64** с приоритетом **Vulkan** и поддержкой **DX12** (поверх уже проверенного общего ядра, glTF 2.0 PBR/skinning/animation, directional shadow, M4-редактора и MCP). Существующий 2D-код (`entities`, `collect-project`, 2D-тесты) сохраняется без разрушающего удаления как проверенный фундамент, но **M3 (отдельная 2D-игра и 2D-приёмка 1.0) переводится в post-1.0 / non-gating статус**. В редакторе и standalone приоритет отдаётся 3D-сценам: `scene3d_meshes` перенесён в [luxury_runtime::scene3d_meshes](../../crates/luxury-runtime/src/scene3d_meshes/mod.rs), чтобы и standalone player, и редактор `luxury-egui-spike` (`build_3d_editor_frame`) рисовали полноценные 3D glTF-меши, PBR-освещение и directional shadow.

**Последствия и проверка.** Критический путь 1.0 теперь: общие core/scene/MCP + M4 3D-редактор (`CommandGateway` + `egui-wgpu`/`egui-winit`) + M5 runtime UI/accessibility + M7 3D playable (`samples/gltf-walk-project`) + M8/M9 Windows release. Проверено полным `verify` (`249 passed`) и offscreen GPU-тестами `luxury-egui-spike` на RTX 3060 Vulkan и DX12 (включая `egui_wgpu_renders_3d_gltf_and_shadow_with_editor_panels_offscreen`). Пересмотр — только при явном решении владельца вновь сделать 2D обязательным продуктовым гейтом 1.0.

## ADR-024 — Pure-Rust сетевой стек `std::net::UdpSocket` + `Sha256` MAC вместо `unsafe`/внешних QUIC-зависимостей (accepted 2026-12-08)

**Проблема.** Фаза 6 требует детерминированного многопоточного транспорта для 100+ игроков с надёжной и секвенсированной доставкой (`ReliableOrdered`, `ReliableUnordered`, `UnreliableSequenced`), cell-квантованием позиций/кватернионов, клиентским предсказанием и сервером без нарушения `unsafe_code = "forbid"` и offline `Cargo.lock`-ограничений.

**Решение.** Реализован чистый safe Rust крейт `luxury-net` поверх `std::net::UdpSocket`, битового упаковщика `BitWriter`/`BitReader`, каналов надёжности `ReliableEndpoint`, 8-байтового truncated `Sha256` session MAC и встроенного `NetworkConditionSimulator` для CI-проверок при потерях/джиттере.

**Последствия и проверка.** Нулевая внешняя сетевая transitive-зависимость и zero `unsafe`; подтверждено доставкой `200/200` упорядоченных сообщений при `20%` потерь + джиттере и интеграционным loopback-тестом `luxury-server`. Пересмотр — при появлении требования интернет-NAT-punchthrough или шифрования уровня DTLS/Noise на внешнем публичном хостинге.

## ADR-026 — Атомарная миграция `wgpu 30.0.2` + `egui 0.38.1` + `skrifa 0.49.0` (accepted 2026-12-23)

- **Контекст:** Dependabot открыл PR `#2–#5` на `egui 0.38.1` (`egui-wgpu 0.38.1` требует `wgpu ^30.0`) и `skrifa 0.50.0`. При этом `epaint 0.38.1` зависит от `skrifa ^0.49.0` (`read-fonts ^0.46.0`), поэтому `skrifa 0.50.0` привёл бы к дублированию `skrifa` и `read-fonts` в `Cargo.lock`.
- **Решение:** Выполнить единую атомарную миграцию `wgpu 29.0.4 → 30.0.2`, `egui`/`egui-wgpu`/`egui-winit`/`epaint_default_fonts 0.35.0 → 0.38.1`, и выровнять `skrifa` в `apps/player` на `=0.49.0` (0 дубликатов `wgpu`/`naga`/`egui`/`epaint`/`winit`/`font-types`/`read-fonts`/`skrifa`). `skrifa 0.50.0` откладывается до следующего обновления `egui`/`epaint`.
- **Изменения API:** `wgpu::VertexState::buffers` (`&[Option<VertexBufferLayout>]`), `BufferSlice::get_mapped_range() -> Result<BufferView, MapRangeError>` (явная обработка без `unwrap`/`expect` в production), `Queue::present(frame)` вместо `SurfaceTexture::present()`, директива `enable wgpu_binding_array;` в `mesh_bindless.wgsl` (`naga 30.0.2`); `egui 0.38` / `epaint 0.38`: `textures.set` хранит `SmallVec<[ImageDelta; 1]>`, `TexturesDelta::clear()` обязателен перед drop (в т.ч. в `EguiOverlayRenderer::paint_to_view`, `Drop`, `--headless-check` и unit-тестах), `Visuals::code.bg_color`, `Id::unique`, удалён `RawInput::modifiers` (в тестах используется `Event::ModifiersChanged`). Также заменены missing-glyph символы `↺`/`→` в UI редактора на ASCII `Reset`/`->`.
- **Последствия:** `20` прямых / `219` внешних крейтов Windows (`0` без лицензии, `0` non-`crates.io`, `0` GPL-only/AGPL-only). `winit 0.30.13` и `unsafe_code = "forbid"` сохранены без изменений.
- **Чистый A/B перформанса (`wgpu 29.0.4` `2323bab` vs `wgpu 30.0.2` `12eb4c5`, `--release --offline --locked`, `RTX 3060`, `3×600` steady кадров, чередование `A/B/A/B`, `--sync-gpu`, `23/24` `[CLEAN]` `< 10%` GPU util):** **регрессий `>5%` с непересекающимися диапазонами не подтверждено ни на одном приоритетном тире.**
  - `highpoly_10m` DX12: `total_frame_ms` `A=11.656 [11.414..11.767]` vs `B=11.497 [11.415..11.607]` (**`-1.36%`**, clean-only `A=11.590` vs `B=11.497`, **`-0.81%`**; `SceneMain -1.38%`, `DepthPrepass -1.32%`, `HiZDownsample -5.88%`).
  - `res_4k_4x` Vulkan: `total_frame_ms` `A=6.171 [6.155..6.178]` vs `B=6.193 [5.999..6.473]` (**`+0.36%`**, `SceneMain -0.05%`, `SSAO +1.10%`, `PostTonemap +2.95%`).
  - `highpoly_10m` Vulkan: `A=8.676 [8.673..8.698]` vs `B=8.716 [8.626..8.729]` (**`+0.46%`**).
  - `res_4k_4x` DX12: `A=8.083 [8.071..8.262]` vs `B=8.105 [8.026..8.540]` (**`+0.27%`**).
  - **Причина прошлых скачков `+10.5%` / `+9.5%`:** стробоскопический алиасинг 3-слотового неблокирующего кольца `GpuTimestampProfiler` с периодическими каскадами `ShadowC2` (раз в 4 кадра) и `ShadowC3` (раз в 8 кадров, `prepass_encode.rs:69-73`) в unthrottled-цикле `stress_bench` — старый `last_profile()` повторно читался и пропускал ~95% кадров (доходило до `0` сэмплов `C2/C3`). По фактическому wall-clock (`elapsed_s` за 660 кадров) и при 100%-ном поэкземплярном сэмплировании (`--sync-gpu`, `600/600`) счётчики и времена `wgpu 29.0.4` и `30.0.2` совпадают в пределах `±1.4%`.

## ADR-025 — Формат потоковых архивов `.luxpak` (`4 KiB` выравнивание, чистый Rust LZ77, отложенный внешний транскодинг/скриптинг) (accepted 2026-12-08)

**Проблема.** Открытый мир 4×4 км требует выборочного zero-wait стриминга отдельных LOD-уровней и мипов с защитой от повреждений и compression bombs без добавления C/C++ обвязок (`zstd-sys`/`lz4-sys`) или `wasmtime`/`mlua` до отдельного security-аудита.

**Решение.** Введён собственный формат `.luxpak` (`LUXPAK01`, 4 KiB выравнивание, SHA-256 на каждую запись, ограниченный LZ77-кодек в `crates/luxury-assets/src/luxpak.rs`), оптимизация кэша вершин / `LOD1..LOD3` / `f16`+octahedral упаковка (`mesh_opt.rs`), иерархические `PrefabDocument` с overrides (`prefab.rs`) и транзакционный `DebouncedWatcher` / `HotReloadRegistry` (`hot_reload.rs`). Полноценный BC7/KTX2 транскодер и WASM/Rhai sandbox scripting-VM оформляются отдельными этапами при подключении аудитированных чистых Rust-крейтов.

**Последствия и проверка.** Нулевые C-биндинги и `unsafe_code = "forbid"` сохранены; случайный доступ к `LOD2` и отказ на compression bomb/битый хэш подтверждены юнит-тестами. Пересмотр — при утверждении чистых Rust крейтов для BC7 (`intel_tex_2` unsafe не допускается без исключения) и sandboxed scripting (бюджет `< 0.5 ms/tick`).
- **Промежуточный срез (2026-12-25, `ADR-025` НЕ закрыт):** добавлены декларативные hot-reload правила `rules.json` v1 (`on_enter`/`on_interact` → `set_light`/`set_body_active`, `crates/luxury-scene/src/rules.rs`, `crates/luxury-runtime/src/rules3d.rs`, `apps/player/src/hot_reload.rs`, `games/quiet-bay-beacon/rules.json`). Это **не** скриптовый язык (нет выражений/циклов/функций/FS/сети/shell); удаление правила не откатывает уже выполненные изменения мира. Полноценный sandboxed scripting и BC7/KTX2 транскодер остаются открытыми.

## Шаблон нового ADR

ID / дата / proposed-accepted-superseded; проблема; ограничения; два реальных варианта; выбранный вариант; последствия; способ проверки; условие пересмотра. Не нужен отдельный файл на каждую мелкую функцию.

## Исправления к прежним предположениям

- Кэш нельзя безопасно считать мусором только по возрасту; полная очистка после каждого build ухудшает итерацию.
- `opt-level = 3` ускоряет исполнение лишь в некоторых нагрузках и увеличивает время компиляции; это не настройка «быстрой сборки».
- Fixed step не доказывает детерминизм разных CPU/версий физики.
- Много crates не гарантирует быструю компиляцию. Split — по ownership и независимому dependency graph.
- Запреты Arc, всех аллокаций или прямых вызовов сами по себе не являются хорошей архитектурой.
- Размер контекста и название AI-модели не гарантируют качество движка. Результат доказывают компилятор, тесты, profiling и воспроизводимые сборки.
