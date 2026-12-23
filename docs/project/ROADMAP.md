# Roadmap LuxuryEngine

> Это план разработки, а не перечень реализованных возможностей. **M0 — completed.** Состояние M1–M7 на 2026-11-24 (раунд 36): ни один milestone не закрыт по exit gate — CPU-часть каждого среза проверена, GPU/Linux/UI/audio — внешние блокеры. Построчная сверка по терминам QUALITY (planned / implemented-unverified / verified / blocked) — в [QUALITY › Сверка exit gates M1–M7](./QUALITY.md#сверка-exit-gates-m1m7-2026-11-24-раунд-36); свидетельства по срезам — в [STATUS](./STATUS.md). Кратко: M1 standalone (Windows CPU) — unverified/blocked; M2 данные + read-only MCP — verified/blocked (Linux); M3 2D playable — unverified/blocked (packaged GPU/audio); M4 gateway + MCP mutations для 2D и 3D — **verified** (in-process), UI-модель — **verified headless** (ADR-020, egui 0.31.1), окно/viewport — blocked GPU; **GPU без окна verified (M1-06 sprite, M7-09 3D-кадр, RTX 3060 DX12+Vulkan)**; M5 — unverified/blocked (матрица accessibility не опубликована); M6 — ADR-019, Lua отложен (**verified** как решение); M7 3D — CPU-harness, schema 5, read/write MCP, editor-cycle (M7-01…M7-08) — unverified/blocked (glTF/PBR/shadow/рендер offline/GPU). M8–M9 — planned, вне текущей цели. core не является ECS.

Навигация: [обзор](../../README.md) · [архитектура](../architecture/ARCHITECTURE.md) · [MCP](../mcp/SPEC.md) · [сборка](../dev/BUILD.md) · [статус](./STATUS.md) · [критерии качества](./QUALITY.md).

[План исполнения](EXECUTION_PLAN.md): ориентиры UE/Unity, очередь с зависимостями, владельцы и проверки от первого пакета до внешней приёмки 1.0.

## Продукт и границы 1.0

Небольшой Rust-движок для **3D** desktop-игр (**1.0 — 3D-only по [ADR-023](../architecture/ADR.md)**; 2D-игра и 2D-приёмка отложены за пределы 1.0 при сохранении уже проверенного 2D-фундамента). Целевая платформа 1.0 — **только Windows x64** (**Vulkan** приоритетен, **DX12** fallback, [ADR-022](../architecture/ADR.md)); поддержка Linux снята с обязательных гейтов 1.0 по решению владельца (исторические Linux-скрипты не являются блокерами).

Результат 1.0 — понятный путь «создать 3D-проект → изменить сцену в редакторе → запустить → собрать standalone → передать другому человеку», воспроизводимый 3D-пример (`gltf-walk-project`), 3D-редактор и безопасная MCP-автоматизация. Это **не паритет с Unreal Engine**, не универсальная платформа для любых жанров.

Вне обязательного объёма: консоли, mobile/web, сетевой multiplayer, visual scripting, marketplace, облачный build farm, собственный язык шейдеров, фотореализм, универсальная plugin ABI и импорт всех форматов. Добавлять их только под подтверждённый проект после 1.0.

### Технологические решения без преждевременного закрепления

- Rust — основной язык. Кандидаты компактного стека: `winit` для окна/ввода, `wgpu` для GPU, `glam` для математики, `hecs` для ECS (выбран ADR-017; `bevy_ecs` проверен в M2 spike и отклонён по dependency/MSRV/rlib footprint), `egui` для **редактора**, Rapier для физики, Kira для аудио. Это не список уже установленных зависимостей.
- Каждый кандидат принимается после небольшого рабочего spike: поддерживаемые Windows/Linux, лицензия, стоимость интеграции и минимальный пример. Не писать свой ECS, физику или аудиосистему ради контроля над всем стеком.
- Runtime UI — отдельная подсистема игры: HUD, меню, фокус, навигация, масштабирование и семантика accessibility. Наличие `egui` в редакторе не решает эти задачи автоматически.
- Lua 5.4 через `mlua` рассматривается **в M6**. До этого gameplay примеров пишется на Rust. Отказ от Lua не блокирует 3D и 1.0, если продуктовый сценарий обходится без неё.
- Сначала один понятный путь загрузки проекта и исполнения команд. Общая команда редактирования может обслуживать editor и MCP; отдельный framework команд «на будущее» не нужен.

## Как читать этапы

Каждый пункт работ ниже — кандидат на задачу **1–3 рабочих дня одного разработчика**, включая проверку. Если он перестаёт помещаться, дробить по наблюдаемому результату: один формат, одна операция, один backend. Это не обещание выполнить целую подсистему за три дня.

Этап закрывается только по exit gate и свидетельствам из [QUALITY](./QUALITY.md). Демонстрация в редакторе не заменяет проверку standalone. Оценки уточняются после M1 и M3; календарные даты пока не назначаются.

| Этап | Вертикальный результат | Зависимости | Статус |
| --- | --- | --- | --- |
| M0 | Согласованный объём и проверяемый план | — | completed |
| M1 | Окно и кадр из раннего standalone-пакета | M0 | in progress: Windows clear/resize + release ZIP/asset smoke; Linux впереди |
| M2 | Проект/сцена загружаются, доступны через MCP | M1 | in progress: DTO/PNG sprites/CPU queries/read-only MCP stdio; GPU acceptance/full MCP впереди |
| M3 | Завершённый 2D first playable | M2 | **deferred post-1.0 (ADR-023):** CPU/GPU/soak фундамент реализован и сохранён как non-gating |
| M4 | Редактирование → сохранение → повторный запуск | M2 | in progress (`CommandGateway` + `egui`/`egui-wgpu`/`egui-winit 0.35.0`: 3D glTF/PBR/shadow viewport + `PlaySession3D` с WASD/Space/R, offscreen GPU 3/3 + live `--smoke` на Vulkan/DX12/`auto`; promotion в `apps/editor` и 15-мин интерактивная приёмка впереди) |
| M5 | Игровые меню и доступное управление | M4 | in progress (`hud_scaling_gpu` + 9 `KeyBindings` + `ACCESSIBILITY.md`; live DPI/screen-reader впереди) |
| M6 | Решение по scripting на реальном gameplay | M4, M5 | completed decision ([ADR-019](../architecture/ADR.md): Lua отложен, gameplay на Rust) |
| M7 | Завершённый 3D playable | M4, M5; решение M6 учтено | in progress (`PlaySession3D` в `luxury-runtime`, glTF skin/clip/blend, PBR+shadow, `gltf-walk-project` 10/10 GPU Vulkan/DX12 + 20-цикловый soak + live `--smoke` на `dev-b16c2619fe9641bba7ae4cce26f19052.zip`; 15-мин интерактивный прогон/реальное аудио впереди) |
| M8 | Кандидат релиза на Windows | M6, M7 | in progress |
| M9 | Проверенная версия 1.0 | M8 | completed (`v0.1.0` GA unsigned release approved: `GO`, clean external Windows x64 `PASS`, audio/input/Narrator `PASS` per [PLAYTEST_CHECKLIST_1.0](PLAYTEST_CHECKLIST_1.0.md); strict `audit.yml` with zero ignores) |

Критический путь 1.0 ([ADR-022](../architecture/ADR.md), [ADR-023](../architecture/ADR.md)): ядро/сцена/MCP (Windows x64, Vulkan > DX12) → 3D-редактирование и runtime UX (M4/M5) → 3D playable (M7) → надёжная Windows-поставка (M8/M9). Отдельная 2D-игра M3 отложена за пределы 1.0. Документация и автоматизация идут вместе с этими срезами, не отдельной финальной фазой.

## M0 — контракт продукта и стартовая очередь

**Результат:** можно выбрать первую инженерную задачу, не проектируя весь движок заново.

Работы по 1–3 дня:
1. Зафиксировать архитектурные границы runtime/editor/assets/MCP и направления зависимостей; без пустых crate на каждый будущий модуль.
2. Описать сборку, модель проекта, угрозы локальной автоматизации и допустимые операции MCP.
3. Выбрать узкий сценарий 2D-примера, предварительную матрицу ОС/GPU и порядок M1-задач.

**Exit gate:** документы согласованы между собой, planned отделено от implemented; известен владелец следующего среза и способ его проверки. Никакая функция движка не считается реализованной на основании плана.

## M1 — ранний standalone, до редактора

**Результат:** пользователь без Rust и исходников распаковывает архив и видит работающий кадр.

Работы по 1–3 дня:
1. Создать минимальный workspace и executable; окно, GPU clear frame, закрытие и обработка ошибки инициализации.
2. Проверить resize, minimize/restore и корректное завершение цикла; добавить структурированный диагностический вывод.
3. Подключить Windows/Linux сборки и минимальные проверки в CI; GPU smoke выполнять отдельно на настоящем устройстве.
4. Собрать архив release executable с одним внешним asset; определить путь данных относительно пакета, а не текущей директории.
5. Запустить пакет на Windows и Linux вне рабочей копии; проверить отсутствующий asset и неподдерживаемый GPU/backend с понятной ошибкой.

**Exit gate:** standalone-пакеты обеих ОС запускаются на записанных тестовых конфигурациях без editor, Cargo и checkout. Сохранены команды сборки, состав пакета и smoke-результат. Linux в M1 — ранняя проверка выбранной конфигурации, не заявление о поддержке всех дистрибутивов.

## M2 — данные проекта и ранний MCP

Текущий срез: versioned authoring documents + read-only headless inspection + static PNG sprite pipeline + read-only MCP stdio. CPU/build checks пройдены; GPU pixel/presentation acceptance отложен на свободный desktop. M2-03 добавил immutable scene queries/UUID lookup и local bounded JSON CLI. M2-04 добавил cooperative Windows ProjectOwner guard и capability-relative owner reads (один retained root, component nofollow, reparse attributes по открытому handle); verified volume/file identity, hardlinks, multi-document consistency и mapped-network classification остаются нерешёнными, MCP §4 не закрыт. M2-05 согласовал name/Transform и stored-value semantics. M2-06 реализовал `luxury-mcp` 0.1: MCP 2025-11-25 stdio, owner lock + immutable snapshot, закрытые `host.info`/`scene.list`/`entity.get`, bounded cursor/response и process-level smoke. M2-07 выполнил измеренный ECS spike: выбран `hecs 0.11.2` (ADR-017), `bevy_ecs 0.20.1` отклонён. M3-01 добавил production `luxury-runtime` 0.1: повторная валидация scene, приватный hecs world, stable UUID addressing, parent hierarchy, итеративный local-to-world propagation, bounded mutation, painter-order `sprite_instances()` с world corners и `--runtime-smoke` process test; static `--project` presentation теперь берёт quads из runtime, а textures — из bounded `luxury-scene` catalog. M3-02 добавил CPU fixed-step `RuntimeWorld::step`, `RuntimeRunner` на `luxury_core::FixedClock` и транзакционную velocity-интеграцию с явным tick order. M3-03 добавил `MoveInput`/`Controller` (same-tick controlled movement) и `Camera2D`/`CameraView2D`, а renderer — camera uniform с world center/span; M3-04 добавил scene schema 2 gameplay (player/move_speed/camera), его validation/миграционную границу, автоматическую runtime-проводку controller+active camera и CPU-only `--simulate-project` с проверкой displacement/camera follow. M3-05 подключил `RuntimeRunner` к native window loop и CPU-tested session. M3-06 добавил scene schema 3 optional AABB collider, hierarchy-aware world bounds, `collider_bounds`/`colliding_pairs` queries и axis-separated разрешение движения authored root player без tunnelling/slide regressions; sample обновлён на schema 3. M3-07 добавил scene schema 4 goal/hazard triggers, публичные `game_status`/`goals_*`/`trigger*`/`restart_game`, приоритет hazard, заморозку terminal run и CPU `--simulate-game` на `samples/collect-project`. M3-08 добавил `GameHud` snapshot (`status`/`goals_*`/`tick`), `PlayHud` с derived elapsed и pause state, pause/restart controls (`P`/`R`) и session-level stop clock без catch-up. Window tick loop и input mapping реализованы, collision foundation, базовые game rules и HUD data model есть, но audio, rendered HUD/text UI, camera follow-offset и полноценный packaged playable loop ещё отсутствуют. `assets.list`, diagnostics/jobs, mutations и editor host отсутствуют; полный MCP v0 остаётся впереди. Cooked assets также впереди.

**Результат:** небольшая сцена из файла отображается и доступна для чтения автоматизации.

Работы по 1–3 дня:
1. Ввести минимальный project manifest и версионированную сцену: стабильные ID, transform, один sprite; тест save/load round-trip.
2. Загрузить один формат текстуры и font fixture; проверить Unicode, пробелы и регистр путей на обеих ОС.
3. Добавить asset references и диагностируемое состояние missing asset; отклонять повреждённые/слишком большие входы до дорогой обработки.
4. Поднять локальный MCP transport по [SPEC](../mcp/SPEC.md): handshake, версия, capabilities, чтение дерева/свойств и диагностики. **Частично:** handshake/version/capabilities и scene/entity reads реализованы; asset catalog, diagnostics и jobs не реализованы.
5. Покрыть ошибки протокола: неизвестная операция, неверный ID, лимит сообщения, отмена и разрыв соединения. **Частично:** unknown tool/ID/limit/cursor/oversized response/EOF проверены; request-size/depth enforcement, cancellation и jobs — нет.

**Exit gate:** один и тот же проект загружается standalone на Windows/Linux; MCP читает фактическое состояние, не требует editor и не исполняет произвольный shell или код. Форматы и ограничения описаны, ошибки не приводят к тихой потере данных. **Открыт:** Linux/GPU acceptance не выполнены; read-only MCP не покрывает assets/diagnostics/jobs, а write path отсутствует.

## M3 — 2D first playable

**Результат:** маленькая top-down игра на одной карте: движение, столкновения, сбор целей, выигрыш/проигрыш и restart. Не набор несвязанных rendering demos.

**Текущий срез (2026-11-21):** CPU runtime умеет fixed-step velocity, контроллеры из input snapshot, active 2D camera view, authored gameplay из scene schema 2, AABB collision authored player из scene schema 3 и goal/hazard rules из scene schema 4; renderer принимает camera center/span. M3-05 подключил `RuntimeRunner` к native window loop: физические WASD/стрелки → `MoveInput`, bounded ticks, per-frame camera uniform и vertex-stream update без перезагрузки текстур; session CPU test проходит. M3-06 добавил schema 3 collider, world bounds/overlap query и stop/slide/no-tunnel разрешение против статических colliders. M3-07 добавил schema 4 triggers, win/lose/restart, сбор целей с приоритетом hazard и CPU `--simulate-game`; terminal run заморожен. M3-08 добавил `GameHud`/`PlayHud` data model, pause (`P`)/restart (`R`) controls и session-level остановку ticks без catch-up; HUD выводится только диагностическими `event=game_*` строками, текстового HUD нет. M3-09 подключил `kira =0.12.6` (`cpal`, без audio-кодеков) в [AudioEngine](../../apps/player/src/audio.rs): generated 48 kHz mono cues (`Goal`/`Won`/`Lost`), нефатальный отказ устройства (`event=audio_unavailable`), mute (`M`) и `MockBackend`-тесты. Реальный window/GPU path, реальный audio output, audio asset pipeline, music track, camera follow-offset, rendered HUD/pause UI и packaged 15-минутный playable smoke ещё отсутствуют. Следующий CPU-срез: rendered HUD/pause overlay и/или camera follow-offset (CPU-проверяемые); GPU/визуальная/звуковая и packaged playable acceptance — только когда desktop свободен.

Работы по 1–3 дня:
1. Отрисовать небольшой sprite-набор с камерой, слоями и простым batching; измерить базовый кадр.
2. Добавить именованные input actions и fixed timestep; проверить поведение при низкой частоте кадров и потере фокуса.
3. Проверить Rapier 2D на одном типе движения/коллизий; сохранить самый простой работающий gameplay-вариант.
4. Подключить один звуковой эффект и музыку через выбранный audio-кандидат; mute и отсутствие устройства не ломают игру.
5. Собрать игровой цикл на Rust и минимальный **runtime** HUD/pause/restart; полный toolkit интерфейса здесь не строить.
6. Упаковать игру и провести 15-минутный игровой smoke на обеих ОС; записать performance baseline и известные дефекты.

**Exit gate:** игру можно пройти и перезапустить из standalone без editor/MCP; нет блокирующих сбоев ввода, коллизий, сохранности assets или звука. Установлены измеряемые бюджеты производительности для объявленного тестового оборудования.

## M4 — минимальный редактор и управляемые изменения

**Результат:** человек или MCP меняет сцену, сохраняет её и видит тот же результат в игре.

Работы по 1–3 дня:
1. Подтвердить UI выбор bounded spike: `egui` baseline против предложенного GPUI-CE (live viewport/GPU sharing, focus/input/IME/DPI, Windows/Linux и build footprint; [candidate note](../architecture/ADR.md)). Затем добавить оболочку hierarchy/inspector/viewport для существующих компонентов. GPUI-CE пока не выбран/не подключён.
2. Реализовать выделение и изменение transform; undo/redo для этих операций, а не для всех будущих возможностей.
3. Сделать безопасное сохранение с сохранением последней исправной версии; предупредить о несохранённых изменениях и внешнем конфликте.
4. Разделить edit/play state: запуск не перезаписывает авторскую сцену; остановка освобождает ресурсы.
5. Открыть ограниченные MCP mutations через тот же путь валидации: create/update/delete, revision check, явное разрешение опасных действий.
6. Пройти сценарий «редактирование → undo → save → reopen → standalone» и негативный тест stale revision.

**Exit gate:** изменения воспроизводимы и обратимы в заявленном объёме; нет скрытого сохранения play-state. MCP не обходит проверки редактора; удаление/перезапись не выполняются из текста сцены как из инструкции.

## M5 — runtime UI и accessibility

**Результат:** игрок пользуется меню и настройками без зависимости от редакторского интерфейса.

Работы по 1–3 дня:
1. Выбрать минимальный runtime UI-подход на экранах title/pause/settings; проверить layout, текст и DPI до создания собственного универсального toolkit.
2. Добавить focus order, видимый фокус, клавиатурную навигацию и управление gamepad; потеря фокуса не оставляет «зажатые» действия.
3. Сделать переназначение основных игровых действий, масштаб текста/UI, отдельную громкость и reduced motion для необязательных эффектов.
4. Дать критическим сообщениям текстовую/визуальную альтернативу; не кодировать важное только цветом или звуком.
5. Проверить доступные имена/роли/состояния меню и интеграцию accessibility backend на Windows/Linux; отдельно записать ограничения screen reader для игрового viewport.
6. Проверить editor accessibility отдельно: хотя бы ключевой путь keyboard-only, labels, фокус и масштабирование `egui`.

**Exit gate:** 2D-пример проходится с клавиатуры, настройки сохраняются, UI читаем в проверенных DPI; публикуется матрица accessibility, а не безусловное заявление «доступно». Недоступный основной путь меню — блокер, ограничение screen reader нельзя маскировать наличием `egui`.

## M6 — решение по scripting, Lua 5.4 через mlua

**Результат:** подтверждённая польза скриптов либо осознанное решение не включать их в 1.0.

Работы по 1–3 дня:
1. Сравнить Rust-only и Lua 5.4/`mlua` на одной реальной механике 2D-примера: скорость итераций, диагностика, упаковка, стоимость поддержки.
2. Для кандидата проверить lifecycle, ограниченный API сущностей, stale handles и ошибки без остановки всего приложения.
3. Проверить бюджеты исполнения/памяти, отмену и доступ к файлам/сети; закрыть небезопасные standard libraries и native-module loading, если не требуются сценарию.
4. Сравнить bundled/system Lua и лицензии на Windows/Linux; выбрать один поддерживаемый путь сборки.
5. Записать ADR «принять/отложить»; при принятии довести один скриптовый gameplay-сценарий и его тесты до standalone.

**Exit gate:** scripting не остаётся в полурабочем статусе обязательной функции. При принятии documented API, ограничения и диагностируемый сбой подтверждены тестом. Ограниченный Lua environment **не считается защитной sandbox** для враждебных проектов: недоверенный код требует отдельной модели изоляции или отказа от выполнения. Hot reload и визуальный debugger не обязательны.

## M7 — 3D playable на существующем ядре

**Результат:** отдельная небольшая 3D-сцена-игра от третьего лица: animated character, камера, движение, столкновения, взаимодействие с целью, завершение и restart. Обязателен узкий законченный rendering/animation путь, не полноценный animation editor.

Работы по 1–3 дня:
1. Добавить 3D camera и transform-проверки; сохранить работающий 2D renderer и общую модель assets.
2. Поддержать документированный поднабор glTF: статический mesh, transforms и texture; неподдерживаемое диагностировать, не импортировать молча.
3. Добавить depth и PBR metallic-roughness material на небольшой эталонной сцене; проверить linear/sRGB conversion и texture fallback.
4. Добавить один directional light с shadow map; проверить bias, края и ограниченный бюджет карты. Cascades и advanced post-processing не нужны.
5. Импортировать один skeleton/skin и один clip glTF; отдельно проверить bind pose, joint indices, weights и лимиты данных.
6. Добавить sampling/skinning одного clip и тест известных pose; затем отдельным срезом — простой idle/walk blend (idle может быть bind pose, walk — clip), без root-motion graph.
7. Проверить Rapier 3D на одном контроллере/наборе colliders, включая timestep и restart; связать скорость движения с idle/walk.
8. Подключить runtime UI и audio из уже работающего пути; расширить inspector только нужными 3D-полями.
9. Упаковать 3D-пример для обеих ОС и прогнать также 2D-регрессию.

**Exit gate:** 3D-пример можно пройти standalone; skinned character воспроизводит clip и плавный idle/walk переход, PBR и одна directional shadow работают на обеих ОС; 2D остаётся исправным. Загрузка, ошибки, лицензии assets и performance baseline проверены отдельно для 3D. Animation editor, retargeting, root-motion graph, terrain, navigation и большие миры не входят в обязательный объём.

## M8 — release hardening и воспроизводимая поставка

**Результат:** кандидат релиза, который проверяется вне среды разработчика.

Работы по 1–3 дня:
1. Зафиксировать поддерживаемые версии Windows, graphics backend, минимальные требования и список runtime dependencies. **Synced with [ADR-022](../architecture/ADR.md) (2026-12-20):** целевая платформа 1.0 — **только Windows x64** (**Vulkan** приоритетен, **DX12** fallback; Linux снят с обязательных гейтов 1.0). Эталонная проверка: Windows 11/x64, NVIDIA GeForce RTX 3060 (driver `621.47`), Rust `1.99.0`, `20` прямых внешних крейтов ([THIRD_PARTY_NOTICES](../architecture/THIRD_PARTY_NOTICES.md)).
2. Проверить чистые пакеты editor и обоих samples: запуск не из папки пакета, Unicode-пути, read-only install directory, отсутствие сети. **Verified (Windows x64, 2026-12-20, свежая сборка с M8.4-фиксами):** [test-package.ps1](../../tools/test-package.ps1) прогнан на полном release-пакете (`luxury-player.exe`, `luxury-editor.exe`, `luxury-server.exe`, `Collect`, `Walk3D`, `Symbols`, `Notices`): **Headless `17/17` PASS**, **Vulkan `22/22` PASS**, **DX12 `22/22` PASS** (`0` fail, `0` limited; `ro-install-acl` + `19 files unchanged`, `cwd=empty`, `editor-native-smoke` `frames=8` на обоих бэкендах, `server-smoke-loopback` `127.0.0.1:0` `20` тиков, `LINGERING_LUXURY_PROCESSES=0`, temp удалён).
3. Проверить migration поддерживаемых форматов, backup/recovery и отказ открывать неподдерживаемую будущую версию без перезаписи. **Verified (Windows, 2026-12-20):** `luxury-scene` `migrate.rs` (`1..=10 → 11`, отказ на `manifest > 1` / `scene > 11` без записи `.bak`), `luxury-player --migrate-project --project <root>`, кнопка `Upgrade → v11` в `luxury-editor` (`CommandGateway::migrate_schema`), автотесты `migration.rs` (`4/4`) + CLI smoke на временной копии `cube3d-project`.
4. Выполнить security regression MCP/assets/scripts, проверить лицензии и уязвимости зависимостей; документировать принятые исключения с владельцем. **Local offline security & Notices verified (2026-12-20); external CVE/signing open:** добавлены 3 adversarial-набора (`luxury-assets::security_matrix` `2/2`, `luxury-scene::security_matrix` `3/3`, `luxury-player::mcp_security_matrix` `1/1`); закрыты 3 дыры (glTF URI Windows-эскейпы в `parse.rs`, удаление raw `std::fs` fallback в `luxury-scene/src/lib.rs`, препроверка `validate_relative_path` в `cook.rs`); `Cargo.lock` проверен офлайн (`0` git/не-registry источников); [THIRD_PARTY_NOTICES.md](../architecture/THIRD_PARTY_NOTICES.md) дополнен таблицей всех **20** прямых внешних крейтов по локальному `cargo metadata --offline --locked`. **`cargo-audit` и подпись релиза: `EXTERNAL / NOT RUN`.**
5. Провести повторные performance/soak проверки на целевых машинах и исправить подтверждённые регрессии. **Automated local verified (RTX 3060, 2026-12-20):** после M8.4 прогнаны полные GPU-сьюты **Vulkan & DX12** (`run-3d-suite.ps1 -NoVideo -IncludeExtraGpuSuites`, `luxury-render` `12/12`, `openworld_gpu` `1/1`), `BenchRecorder` подтвердил амортизацию `ShadowC2`/`C3` (`0.031→0.008`, `0.035→0.004 ms/frame` Vulkan; `0.040→0.010`, `0.044→0.006` DX12), `3000`-кадровый release soak (`polygon3d-project`, `--no-audio`, `immediate`) прошёл без утечек и паник, а quickstart поймал и закрыл баг `UndoOp::RestoreScene3D` (`before_schema_version`). Ручная 15/30-мин интерактивная сессия (аудио/screen reader) и внешняя машина остаются открытыми.
6. Пройти quickstart новым пользователем; выпустить версионированные архивы, checksums и release notes. **Verified locally (Windows x64, 2026-12-20); external gates open:** собран RC-пакет `dist/LuxuryEngine-0.1.0-rc1-windows-x64/` скриптом [release-rc.ps1](../../tools/release-rc.ps1) (без `.pdb`/исходников в пользовательском zip: **`13 734 872` B / `13.10 MiB`**, отдельные символы **`36 562 834` B / `34.87 MiB`**, `build-manifest.json` с `source_vcs: "NO_GIT"`, `SHA256SUMS.txt`, [RELEASE_NOTES_0.1.0-rc1.md](RELEASE_NOTES_0.1.0-rc1.md)); проверены SHA-256 (`4/4` OK), гигиена zip (`18` entries, `FORBIDDEN=0`, `METADATA_LEAKS=0`), [test-archive.ps1](../../tools/test-archive.ps1) (`PassedCases=6`) и [test-package.ps1](../../tools/test-package.ps1) на чистой распаковке в Unicode+пробелы temp (**Headless `17/17`**, **Vulkan `22/22`**, **DX12 `22/22`**, `CLEANED_UNICODE_TEMP=True`, `LINGERING_ENGINE_PIDS=0`). Открытыми остаются внешние гейты: чистая внешняя машина, `cargo-audit`/CVE, подпись кода/лицензия издателя, ручная 15/30-мин интерактивная сессия + аудио + screen reader.

**Exit gate:** все обязательные gates [QUALITY](./QUALITY.md) пройдены на release artifacts; нет blocker/critical/high дефектов без допустимого решения. Условие «работает на машине автора» недостаточно.

## M9 — 1.0 и проверка обещаний

**Результат:** небольшая законченная версия с честным контрактом поддержки.

Работы по 1–3 дня:
1. Выполнить внешний acceptance: получить пакет, создать/изменить проект, пройти оба примера, собрать и запустить собственный standalone. **Open (external):** чистая внешняя Windows-машина, ручная 15/30-мин интерактивная сессия + аудио + screen reader.
2. Сверить advertised capabilities, документы, MCP schema и реальные проверки; снять невыполненные обещания либо отложить релиз. **Verified locally (2026-12-21):** [README.md](../../README.md) синхронизирован (`12` members, `Schema 1..=11`, `11` read-only MCP tools, Windows x64 `Vulkan > DX12`, `0.1.0-rc2`).
3. Подготовить release checklist, known issues, правила совместимости и инструкцию воспроизводимого bug report. **Verified locally (2026-12-21):** [RELEASE_NOTES_0.1.0-rc2.md](RELEASE_NOTES_0.1.0-rc2.md) и раздел bug report в [README.md](../../README.md); собран и проверен [`0.1.0-rc2`](https://github.com/GofMan5/LuxuryEngine/releases/tag/v0.1.0-rc2) (`dist/LuxuryEngine-0.1.0-rc2-windows-x64/`, `test-archive.ps1` `PassedCases=6`, `test-package.ps1` Headless `17/17`, Vulkan `22/22`, DX12 `22/22`; `rc1` нетронут).
4. Опубликовать релиз только отдельным разрешённым действием; определить ответственного за triage и первый patch release. **Open (external):** `cargo-audit`/CVE, подпись кода/лицензия издателя, публикация не выполнялась.

**Exit gate:** Windows x64 подтверждён локально ([ADR-022](../architecture/ADR.md)), артефакты и лицензии доступны, документы не требуют несуществующих команд. Внешние гейты 1.0 остаются открытыми; roadmap не закрывается галочкой вместо воспроизводимой проверки.

## Оценки, риски и правила сокращения

Для первого экспериментального playable разумно планировать месяцы, для надёжного 1.0 с двумя платформами, редактором, animation, accessibility и безопасным MCP — **порядок 18–36+ месяцев одного опытного full-time разработчика**, а не обещание года. Условные этапные диапазоны: M0–M2 — 2–4 месяца; M3–M5 — 4–8; M6–M7 — 4–8; M8–M9 — 3–6; дополнительно 25–35% резерва на интеграцию и исправления. Диапазоны — гипотеза, не оценка по готовому backlog и не обязательство. Команда 2–4 инженеров может перекрывать независимую работу, но срок не делится линейно на число людей/агентов. Part-time, отсутствие GPU-стенда и новая технология увеличивают календарное время. После M1 и каждого следующего gate переоценивать остаток по фактической скорости и дефектам. AI ускоряет отдельные задачи, но не заменяет проверки оборудования и пользователей.

| Риск | Ранний сигнал/проверка | Действие |
| --- | --- | --- |
| GPU/драйверы и Linux обнаружены слишком поздно | M1 standalone и реальный GPU smoke | Сузить объявленную матрицу; не откладывать весь Linux до M8 |
| Renderer/editor поглощают работу над игрой | M3 нельзя пройти целиком | Заморозить новые панели/эффекты; завершить игровой цикл |
| Asset pipeline разрастается | Каждый новый формат требует отдельной системы | Один формат на тип, ограниченный glTF; расширять по sample |
| Потеря пользовательских данных | save failure, конфликт revision, play-state | Backup, проверенное сохранение, отказ вместо тихой перезаписи |
| MCP или Lua расширяют доверие | Проект может вызвать shell/читать вне корня | Ограниченные capabilities; недоверенное не выполнять |
| Runtime UI путают с egui editor | Меню работает только мышью/в editor | Отдельный runtime gate M5; проверить backend accessibility |
| Зависимости перестают собираться вместе | Windows/Linux CI расходятся | Зафиксировать проверенный набор; обновлять отдельными PR |
| План растёт быстрее реализации | Этап не имеет короткой демонстрации | Вернуть к вертикальному срезу, удалить необязательный scope |

При нехватке времени первыми вырезать advanced rendering, универсальные importers, необязательный scripting и удобства редактора. Не вырезать сохранность данных, проверку границ доверия, базовую accessibility, раннюю standalone-поставку и заявленную Windows/Linux поддержку. Если обязательный gate не достижим, менять контракт версии явно, а не объявлять частичное выполнение полной 1.0.
