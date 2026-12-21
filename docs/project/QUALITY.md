# Критерии качества и готовности

> Это контракт будущих проверок, **не отчёт об их прохождении**. M0 закрыт как согласованный план и проверенный bootstrap; свидетельства по срезам — в [STATUS](./STATUS.md). Состояние exit gates M1–M7 на 2026-11-24 — в разделе «Сверка exit gates M1–M7» ниже: ни один milestone M1–M7 не закрыт по exit gate, CPU-часть каждого среза проверена, GPU/Linux/UI/audio-проверки — внешние блокеры, не PASS.

Навигация: [обзор](../../README.md) · [roadmap](./ROADMAP.md) · [статус](./STATUS.md) · [архитектура](../architecture/ARCHITECTURE.md) · [MCP](../mcp/SPEC.md) · [сборка](../dev/BUILD.md).

## Что означает «готово»

Готовность — воспроизводимый пользовательский результат на заявленной платформе, а не существование модуля, mock или успешный `cargo check`. Для задачи указываются scope, проверка, результат и остаточные ограничения. Для milestone дополнительно нужен его exit gate из [roadmap](./ROADMAP.md).

- **planned:** намерение; кода или достаточных проверок нет.
- **implemented, unverified:** реализация есть, требуемые проверки ещё не выполнены; не засчитывается в release gate.
- **verified:** указан конкретный commit/артефакт, окружение, команда/сценарий и успешный результат.
- **blocked/failed:** проверка невозможна либо обнаружен дефект; причина и следующий шаг записаны.

Документационная задача M0 готова после проверки согласованности и ссылок. Она не требует реализовывать движок, а существование этой страницы не означает прохождение runtime-проверок.

## Definition of Done для инженерной задачи

1. Небольшой сквозной результат описан заранее; изменены только необходимые компоненты, без подсистем «на будущее». Перед задачей, затрагивающей больше одного модуля или добавляющей новый функционал, зафиксированы модули, их зоны ответственности, владелец данных, направление зависимостей и публичные границы.
2. Соблюдён контракт модульной архитектуры из [AGENTS.md](../../AGENTS.md): средний ориентир production-файла **~600 строк**, потолок **1000 строк** для цельных модулей важного функционала (600–1000 только при одной оси ответственности), компактные функции без глубокой вложенности, тонкие `lib.rs`/`main.rs`, крупные тестовые наборы вынесены в `tests.rs`, без `include!`, `pub use *` наружу крейта и дублирования логики; при касании монолитов (>1000 строк или >600 со смешанными обязанностями) применено правило «стоп-крана» и Boy Scout Rule.
3. Есть минимальная адресная проверка: unit для чистой логики, integration для границы подсистем, smoke для окна/GPU/пакета. Тест должен ловить ожидаемую поломку, не только исполнять happy path.
4. Recoverable error возвращает понятную диагностику; нет тихой потери сцены, последнего исправного asset или несохранённых правок.
5. Форматирование, адресные tests и lint пройдены для затронутого scope. Общие изменения проходят финальную проверку workspace; точные команды берутся из [BUILD](../dev/BUILD.md), не выдумываются до появления соответствующих targets.
6. Для UI проверены keyboard-only путь, видимый фокус и масштабирование. Для trust boundary проверены неправильный ввод, лимиты и отказ в доступе.
7. Документация совпадает с поведением; несовместимые API/форматы имеют migration note и тест. Зависимости проверены на лицензию, features, MSRV и совместимость.
8. После сборки записан размер локальных артефактов, включая неуспешную сборку. Проверки, которые не запускались, явно помечены.

## Матрица обязательных gates

| Gate | Начиная с | Критерий |
| --- | --- | --- |
| Headless correctness | M1 | Чистая логика тестируется без окна, GPU, editor и MCP; core не зависит от этих подсистем |
| Standalone | **M1** | **Windows fresh release** запускается из распакованного архива вне checkout, без Cargo/editor и без сети; Collect headless и archive-native DX12/Vulkan smoke verified. **Linux Rust 1.99 `tar.gz`/executable-bit/ldd/manifest/headless help verified in pinned container**; Linux native Vulkan and 15-minute user playthrough остаются open |
| Windows/Linux | M1; полный контракт M8 | **Windows release + DX12/Vulkan GPU smoke verified** на RTX 3060; **Linux Rust 1.99 headless check/test verified** в pinned Docker. Linux `tar.gz` + executable-bit/ldd/headless launch verified in pinned Rust 1.99.0 container; Linux virtual X11 + llvmpipe Vulkan smoke (8 frames/resize/zero-size) and audio-device-unavailable fallback are verified; Linux hardware Vulkan/native desktop remains open; headless CI не заменяет GPU smoke |
| Project persistence | M2 | Стабильные IDs, save/load round-trip, missing/corrupt asset, неизвестная версия и неверный путь дают проверенный результат. **Windows current-source regression suite PASS; Linux owner/path semantics remain open** |
| MCP read-only | M2 | Версия/capabilities, schema validation, errors, limits, cancel/disconnect; чтение не исполняет проектный код. **Windows verified (8 read-only tools):** protocol/schema, `host.info`/`scene.list`/`scene3d.list`/`entity.get`/`assets.list`/`diagnostics.start`/`jobs.get`/`jobs.cancel`, `request_bytes`/`json_depth`/duplicate-keys admission и cooperative/EOF cancel проверены (27 unit + 12 real-stdio); **Linux owner/stdio verification remains open** |
| 2D playable | M3 | CPU/Collect headless, 20-cycle packaged CPU soak, fresh Windows archive path and DX12/Vulkan native Collect frame verified; **packaged 15-minute input/focus/pause/restart/audio acceptance remains open**. Цель, выигрыш/проигрыш и restart должны работать в упакованной игре; звук переживает pause и потерю фокуса |
| Editor и MCP mutations | M4 | Authoring отделён от play; общая валидация, atomic batch, undo, revision conflict и idempotent retry проверены. **verified для 2D и 3D** через engine-owned gateway + in-process MCP-адаптер (M4-10, M7-07, M7-08); интерактивный UI и публичный stdio write — не существуют/закрыты |
| Runtime UX/accessibility | M5 | HUD text scaling, меню `Title`/`Pause`/`Settings` (видимый фокус `FOCUS_BORDER`, переназначение клавиш, глифы `< > - % +`) проверены на offscreen GPU (Windows RTX 3060 DX12 + Vulkan, `hud_scaling_gpu.rs`), `reduced_motion` (`FollowCamera3D` snap/live toggle), `KeyBindings` persistence и `egui-spike` zoom/shortcuts проверены headless; **gamepad input, native interactive window acceptance и screen-reader/Linux checks remain open** |
| Scripting decision | M6 | ADR принять/отложить; при принятии Lua 5.4/`mlua` проверены на обеих ОС, ошибки и бюджеты не оставляют runtime в непонятном состоянии |
| 3D playable | M7 | Third-person sample завершается standalone; glTF skeleton/skin + clip, простой idle/walk blend, PBR metallic-roughness и одна directional shadow проверены на обеих ОС; 2D проходит регрессию; неподдерживаемый glTF диагностируется. **Частично:** CPU-harness, serialized Windows DX12/Vulkan glTF/PBR, authored scene3d/cube3d offscreen, directional shadow offscreen, fresh-release native Windows DX12/Vulkan smoke проходят; полноценное native 3D gameplay, Linux и independent acceptance остаются open |
| Release candidate | M8 | Чистая установка/распаковка, migration/recovery, security, лицензии, измерения и quickstart пройдены на release artifacts. **Подготовлено:** [THIRD_PARTY_NOTICES](../architecture/THIRD_PARTY_NOTICES.md) (201 crate на Windows проаудирован, 0 GPL-only) и [QUICKSTART](../dev/QUICKSTART.md); **свежая пересборка/упаковка release-архивов, Linux closure, CVE scan и soak остаются open** |
| 1.0 | M9 | Независимый пользователь проходит путь проект → редактор → standalone на Windows/Linux; все обещания подтверждены либо удалены |

## Платформы, сборка и бюджет диска

**Windows-first не означает Windows-only.** В M1 фиксируются конкретные версии ОС, GPU, драйверы и graphics backend раннего smoke. К M8 объявляются поддерживаемые Windows/Linux версии, архитектуры CPU и минимальные требования. Нельзя переносить результат одной Linux-конфигурации на все дистрибутивы, X11/Wayland и GPU.

Для каждой поддерживаемой конфигурации проверить: старт, resize, minimize/restore, alt-tab/потерю фокуса, DPI, Unicode-путь проекта, отсутствие audio device и корректный выход. На Linux дополнительно проверить регистр путей, права executable и необходимые shared libraries. Различия desktop/display backend явно включать в матрицу или отмечать неподдерживаемыми.

- CI: formatting, lint, headless tests и builds Windows/Linux. Перед milestone — ручной или автоматизированный smoke на настоящем GPU.
- Один локальный `target/`, один владелец сборок и обслуживания кэша. Не плодить per-agent target и не менять `CARGO_HOME`, чтобы обойти лимит.
- Порог локального `target/`: **8 GiB — warning, 12 GiB — stop перед следующей тяжёлой сборкой**. Это политика, не жёсткая квота; отдельная сборка способна превысить порог.
- Использовать wrapper и порядок из [BUILD](../dev/BUILD.md); фиксировать размеры до/после, включая failed command. Полная очистка не является шагом каждой сборки и требует отдельного разрешения.
- Cooked assets, captures/screenshots, release symbols и `dist` учитывать отдельно. На M1 задать бюджеты по фактическим размерам; не обещать нулевой рост и не удалять исходные assets ради target-лимита.

## Сохранность проекта и assets

Обязательные негативные сценарии: повреждённый manifest/scene, слишком большой файл, отсутствующая текстура, неизвестный component/version, дублированный persistent ID, stale revision, запрет записи и сбой сохранения. Ошибка не должна превращаться в «успешную пустую сцену».

- Сохранение либо завершает валидную запись, либо сохраняет последнюю исправную версию. Проверить прерывание операции и восстановление из backup; гарантии файловой системы описать без обещания невозможного при любом отказе диска.
- Play-state не перезаписывает authoring-state автоматически. Undo поддерживает заявленные editor/MCP операции; неподдерживаемые случаи видимы до изменения.
- Reload/import error сохраняет рабочий asset и показывает ошибку; очищать весь проектный cache для исправления одного файла не требуется.
- Migration проверяется fixture предыдущей поддерживаемой версии. Будущая неизвестная версия открывается с отказом или в явно безопасном режиме, но не перезаписывается.
- Paths ограничены project root; проверяются traversal, абсолютные пути, symlinks/junctions и различия регистра. Одной строковой проверки префикса недостаточно.

## MCP и scripting: границы доверия

Нормативный контракт операций находится в [SPEC](../mcp/SPEC.md). Quality gate проверяет контракт, а не добавляет второй протокол.

Минимальная security regression:
1. Read-only клиент не изменяет проект; grants поступают от host/пользователя, не из аргумента модели или текста asset.
2. Невалидная схема, неизвестный ID, stale revision, quota overflow и путь вне project root отклоняются до побочных эффектов.
3. Atomic batch не оставляет частичного состояния; undo возвращает заявленное исходное состояние; повтор с idempotency key не дублирует изменение.
4. Timeout/cancel/disconnect имеют определённый результат; повторять запрос с неизвестным outcome вслепую нельзя.
5. Текст в сценах, scripts, logs и MCP resources не становится инструкцией на shell/eval/install/network. stdout transport содержит только протокол; диагностические логи не раскрывают секреты.
6. Новые опасные capabilities не включаются по умолчанию. Standalone samples работают без включённого MCP endpoint.

Если M6 принимает Lua, отдельно тестируются endless loop, превышение бюджета памяти, ошибочный handle после удаления сущности, ошибка callback и попытки доступа к запрещённым API. Ограничение библиотек и hooks — **не доказательство изоляции враждебного кода**. Не запускать недоверенный проект только ради просмотра метаданных; до появления полноценной модели изоляции запуск требует явного доверия пользователя. Rust memory safety не заменяет анализ FFI и ресурсных отказов.

## Runtime UI и accessibility — отдельно от editor

| Область | Минимальный acceptance |
| --- | --- |
| Runtime menus/HUD | Title/pause/settings/restart работают в standalone, без egui editor; layout сохраняет читаемость при проверенных разрешениях и DPI |
| Управление | Keyboard-only основной путь; видимый фокус, предсказуемый порядок, выход из диалога; remapping основных действий; gamepad-навигация проверяется отдельно |
| Восприятие | Размер текста/UI регулируется; критическая информация не только цветом/звуком; нет обязательных необозначенных вспышек; reduced motion для необязательных эффектов |
| Семантика | Доступные имена, роли и состояния меню; проверка платформенного accessibility bridge и screen reader на обеих ОС, с описанием пробелов |
| Editor | Labels/shortcuts, keyboard focus и масштабирование проверены для основных authoring-операций; наличие egui не считается готовым аудитом |

Проверять вручную с клавиатурой и доступным screen reader на заявленных ОС; результаты записывать по конкретному сценарию. Не заявлять полной accessibility игрового мира по факту доступности меню. Недоступность основного меню/настроек — release blocker; остальные ограничения проходят явную оценку влияния, а не прячутся в сноске.

## Проверка 3D-среза M7

Минимальный fixture glTF содержит один skeleton, skin и walk clip; idle может быть bind pose. Проверить bind pose, известные joint transforms на выбранных временах, looping и idle/walk blend без скачка корня; отрицательные случаи — неверный joint index, недопустимые weights и превышение лимита joints. Это не требует animation editor или retargeting.

Эталонная сцена проверяет metallic/roughness крайние значения, color space, missing texture fallback, depth и одну directional shadow на неподвижных и движущихся объектах. Зафиксировать shadow resolution и настройки bias для воспроизводимости; screenshot сравнивать с допуском, а не требовать побитового совпадения разных GPU. Вручную подтвердить движение third-person камеры, коллизии и restart вместе с анимацией в обоих standalone-пакетах.

## Производительность и устойчивость

До M3 абсолютные performance-обещания не делаются. В M3 для 2D и в M7 для 3D фиксируется воспроизводимый baseline: release build, машина/ОС/GPU/driver/backend, разрешение, сцена, количество объектов, duration, warm-up и графические настройки.

Стартовые **целевые**, ещё не подтверждённые бюджеты: 60 FPS на выбранном reference hardware, p95 frame time ≤16,7 ms и p99 ≤33,3 ms в стандартном игровом сценарии. Записывать CPU/GPU time, peak RSS, asset load time и размер пакета. После первых измерений утвердить реалистичные бюджеты в статусе до дальнейшей оптимизации; не снижать их молча ради зелёного gate.

- Минимум три одинаковых прогона; сравнивать медианы и распределение кадра, не лучший screenshot FPS. Разницу меньше шума не выдавать за оптимизацию.
- Регрессия более 10% от согласованного baseline — повод расследовать и повторить, а не автоматический доказанный провал; выход за утверждённый бюджет без принятого изменения scope блокирует этап.
- На M3 — 15 минут игры; на M8 — не менее 30 минут soak каждого sample плюс 20 циклов load/play/stop или restart. Повторные циклы не должны показывать устойчивый необъяснённый рост памяти/handles; кэши должны выходить на измеряемое плато.
- Проверять capped fixed timestep catch-up и видимость dropped time. Не обещать сетевой или межплатформенный детерминизм только из-за fixed timestep.
- Оптимизировать измеренный bottleneck; «zero allocations везде» и bespoke allocator не являются gate 1.0.

## Выпуск и тяжесть дефектов

- **Blocker:** нельзя запустить/пройти обязательный сценарий или проверить обязательную платформу; релиз остановлен.
- **Critical:** потеря/порча пользовательских данных, нарушение границ доступа, выполнение недоверенного кода без разрешения; релиз остановлен.
- **High:** частый crash, сломанная основная функция, недоступный основной путь UI; исправить либо убрать затронутое обещание с повторным acceptance. Не закрывать простым waiver.
- **Medium/low:** допустимы только с known issue, влиянием, workaround и владельцем; не должны в сумме разрушать основной сценарий.

Перед 1.0 проверить оба standalone sample и editor из архивов, а не только из target. Пакет содержит необходимые assets, лицензии third-party кода/контента, версию, release notes и checksums. Debug symbols хранятся отдельно по принятой политике; неподписанный пакет не называют подписанным. Installer, auto-update и code signing добавляются только при принятом требовании распространения, не подменяют рабочий архив.



## Сверка exit gates M1–M8 (обновлено 2026-12-07, Windows x64 + 3D-only 1.0 — ADR-022 / ADR-023)

Свежее свидетельство текущего исходника (`rustc 1.99.0/MSVC`, `--offline --locked`): `./tools/build.ps1 -Action verify` **PASS** по всему workspace (`fmt` + `check --all-targets` + `clippy -D warnings` + `250` passed / `0` failed / `28` ignored + `luxury-headless`), `luxury-render` приоритизирует **Vulkan** перед **DX12** (`auto_backend_prefers_vulkan_and_supports_explicit_dx12` PASS). Общие модули `scene3d_meshes` и `play3d` (`PlaySession3D`) перенесены в `luxury-runtime` и подключены как в `luxury-player`, так и в 3D Play-режиме редактора `luxury-egui-spike` (`WASD`/arrows/`Space`/`R` + focus-clear). На **RTX 3060 Vulkan и DX12** пройдены offscreen GPU-тесты (`luxury-egui-spike` 3/3 + `scene3d_mesh_playable_gpu` 10/10), собран свежий Windows release-архив `dev-b16c2619fe9641bba7ae4cce26f19052.zip` (`test-archive.ps1 -RequireCollect -RequireWalk3D` + 20-цикловый soak + 3-run release `--simulate-game3d` медиана `207,19 ms` / Peak RSS `8,17–8,88 MiB`), и подтверждён **live window `--smoke`** на реальном swapchain (`Vulkan`, `DX12`, `auto` → `Vulkan`) для упакованного `luxury-player.exe` и `luxury-egui-spike.exe` (`samples/gltf-walk-project`, `frames=8`, resize `800×450`, `zero_size_guard`). `target` составляет **5,640 GiB**. По [ADR-022](../architecture/ADR.md) Linux снят с обязательных гейтов 1.0, а по [ADR-023](../architecture/ADR.md) M3 2D перенесён за пределы 1.0. **Ни один milestone не объявляется закрытым к публичному релизу 1.0:** остаются 15-минутное интерактивное прохождение/реальное аудио, live 60 FPS / 30-мин 3D soak, promotion в `apps/editor`, CVE scan и независимая приёмка M9.

| Milestone | Exit gate (roadmap) | Состояние | Что проверено (срез) | Что блокирует закрытие |
| --- | --- | --- | --- | --- |
| M1 standalone | Пакет Windows запускается вне checkout; сохранены команды/состав/smoke | **verified CPU/offscreen+live-smoke GPU** (Windows) / **open** (полная сессия) | `dev-b16c2619fe9641bba7ae4cce26f19052.zip` (`package-player.ps1` / `test-archive.ps1` + notices + symbols), Unicode-перенос вне checkout (`gltf-walk-project`), live window `--smoke` (`Vulkan`/`DX12`/`auto`) + offscreen Vulkan/DX12 (RTX 3060); Linux снят ADR-022 | Интерактивная пользовательская приёмка окна вне `--smoke` |
| M2 данные + read-only MCP | Проект грузится на Windows; MCP читает фактическое состояние без editor/shell | **verified** (Windows CPU) | Schema `1..=6`, stable UUID, atomic save + `.bak` + `SaveFault` fault injection + `ProjectOwner`, read-only stdio MCP `2025-11-25` (8 tools incl. `diagnostics.start`/`jobs.*`) с byte/depth/duplicate-key admission; Linux снят ADR-022 | Формальная ревизия security-гейта MCP §8 (при включении публичных write-грантов) |
| M3 2D playable | *(Отложено post-1.0 по ADR-023)* — игра проходится и перезапускается из standalone | **deferred post-1.0 (ADR-023)** (non-gating foundation verified CPU + offscreen GPU) | Существующий 2D-фундамент сохранён: fixed timestep, AABB, goal/hazard, win/lose/restart, Kira cues (MockBackend) + mute, `game_frame_gpu` Vulkan+DX12, 20-цикловый soak | Выведено из 1.0 gate по ADR-023 (при возврате 2D потребуются live window + audio) |
| M4 редактор + MCP mutations | Изменения 3D-сцены воспроизводимы/обратимы; нет скрытого сохранения play-state; MCP не обходит проверки | **verified headless + offscreen GPU + live `--smoke`** / **open** (promotion + live UI) | `CommandGateway` (atomic batch, undo/redo, revision, idempotency, grants, `begin_play`/`end_play`, `scene.save` + `.bak`); `luxury-egui-spike` (`egui`/`egui-wgpu`/`egui-winit 0.35.0`, 14 unit + 3 CLI + 3/3 Vulkan/DX12 offscreen GPU + live `--smoke` Vulkan/DX12/`auto`): shared `luxury_runtime::{scene3d_meshes, play3d}` (`build_3d_editor_frame` + `PlaySession3D` с glTF/PBR/shadow и `WASD`/arrows/`Space`/`R`), 3D Inspector, 3D `--headless-check`, `Play`/`Stop`, `Zoom`, `Ctrl+Z/Y/S`, `render_3d_with_overlay` | Интерактивная приёмка редактирования/Play мышью и клавиатурой в окне, promotion в `apps/editor`, публичные write grants |
| M5 runtime UI + accessibility | UI/меню работают с клавиатуры; настройки сохраняются; UI читаем в проверенных DPI; матрица accessibility опубликована | **verified CPU + offscreen GPU** / **blocked** (живое окно, screen reader) | `MenuScreen::{Title, Pause, Settings}`, 9 переназначений клавиш (`KeyBindings`), внешнее сохранение настроек, `reduced_motion` (`FollowCamera3D`), `hud_scaling_gpu` (`Title`/`Pause`/`Settings` + `0.75..=2.0` на `512×288` и `1280×720`, Vulkan+DX12), [ADR-021](../architecture/ADR.md) (gamepad отложен), [ACCESSIBILITY](./ACCESSIBILITY.md) | Визуальная проверка DPI/контраста и screen reader на живом 3D-окне Windows |
| M6 scripting | Решение принято; scripting не в полурабочем статусе | **verified** (решение) | [ADR-019](../architecture/ADR.md): Lua 5.4/`mlua` отложен (`mlua` отсутствует offline; gameplay пишется на Rust) | — (gate закрыт как архитектурное решение) |
| M7 3D playable | 3D проходится standalone; skinned clip + idle/walk; PBR + directional shadow на Windows Vulkan/DX12 | **verified CPU + offscreen GPU + 3D video/stats suite + live `--smoke`** / **open** (15-мин игра, аудио) | 3D AABB, jump, triggers, glTF skin/clip/blend + negative tests (`>64 joints`, invalid weights), PBR metallic/roughness + texture fallback, depth/near-plane/culling, directional shadow (static/moving caster), `FollowCamera3D` + `reduced_motion`, 10/10 тестов `scene3d_mesh_playable_gpu` + 12/12 `suite3d_gpu` с `.avi` видеозахватом и статистикой (`avg`, `1% low`, `0.1% low`, `max`, `p95`/`p99`) на Vulkan и DX12 (`s11` `1280×720`: Vulkan `43,9 FPS` avg / `37,8 FPS` 1% low vs DX12 `32,0 FPS` avg / `23,5 FPS` 1% low), live `--smoke` `gltf-walk-project`, 20-цикловый soak + baseline (`207,19 ms`); Linux снят ADR-022 | Живое 15-минутное прохождение в 3D-окне и реальное аудио; оптимизация per-frame `MeshBatch` для сцен с множеством мешей (зафиксирована стресс-тестом `s10`) |
| M8 release candidate | Чистая установка/распаковка, migration/recovery, security, лицензии, измерения и quickstart пройдены на release artifacts | **in progress** | [THIRD_PARTY_NOTICES](../architecture/THIRD_PARTY_NOTICES.md) (205 crates Windows), [QUICKSTART](../dev/QUICKSTART.md), свежий `dev-b16c2619fe9641bba7ae4cce26f19052.zip` (`test-archive.ps1` + `soak-headless.ps1` + live `--smoke` + release CLI baseline) | CVE scan, live release baseline 60 FPS, 30-мин 3D soak, утверждение лицензии и M9 приёмка |

Вывод по цели: сквозной путь 3D-движка «3D-проект → 3D glTF/PBR-редактор (`PlaySession3D`) / MCP → сохранение/.bak → standalone 3D ZIP (`gltf-walk-project`)» **подтверждён на CPU, offscreen Vulkan/DX12 GPU и в живом окне `--smoke` (`Vulkan > DX12`)** на Windows x64. До закрытия 1.0 остаются длительное интерактивное прохождение/аудио, live 60 FPS/30-мин 3D soak, `apps/editor` promotion и независимая пользовательская приёмка.

## Минимальная запись свидетельства

Для закрытия задачи/milestone достаточно короткого блока в [STATUS](./STATUS.md) или связанном отчёте, без отдельного framework отчётности:

```text
Scope / milestone:
Commit или идентификатор артефакта:
Дата, ОС, CPU/GPU, driver/backend:
Команда или ручной сценарий:
Ожидание → фактический результат:
Логи/тестовый отчёт/скриншот (если нужен):
Размер target до/после; пакет и прочие caches отдельно:
Ограничения, непройденные проверки, следующий шаг:
```

Скриншот подтверждает внешний вид одного кадра, но не отсутствие crash, прохождение игры или корректность accessibility. Свидетельство относится к конкретной версии; изменение затронутой подсистемы требует повторной адресной проверки.
