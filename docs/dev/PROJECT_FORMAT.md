# Project/scene v4 — M2-01/M3-04/M3-06/M3-07

Реализованы authoring DTO и read-only validator, immutable query snapshot, read-only MCP stdio host, CPU runtime projection и authored gameplay schema; **не ECS editor/save, не real-time player loop и не MCP mutations**. [Код документов](../../crates/luxury-scene/src/document/mod.rs), [loader](../../crates/luxury-scene/src/lib.rs), [runtime](../../crates/luxury-runtime/src/lib.rs), [sample manifest](../../samples/sprite-project/luxury.project.json), [sample scene](../../samples/sprite-project/main.scene.json), [collect sample](../../samples/collect-project/main.scene.json), [MCP host](../../crates/luxury-mcp/src/host/mod.rs).

## Проверка

```powershell
./tools/build.ps1 -Action build -Package luxury-player
./target/debug/luxury-player.exe --validate-project ./samples/sprite-project
./target/debug/luxury-player.exe --simulate-project --project ./samples/sprite-project
./target/debug/luxury-player.exe --simulate-game --project ./samples/collect-project
./tools/build.ps1 -Action test -Package luxury-scene
./tools/build.ps1 -Action test -Package luxury-runtime
```

CLI принимает только отдельный режим `--validate-project <root>`, без GPU options. Root задан вызывающим пользователем; результат stdout — version/IDs/counts, не произвольные labels. Ошибки stderr/nonzero. Открытия окна, presentation content, imports, scripts, network или output writes нет. Это snapshot inspection quiescent local project, не authoring ownership; до MCP нужен exclusive OS lock и проверенная file-access boundary.

## Данные

Manifest по фиксированному имени luxury.project.json содержит schema_version=1, project_id UUID, name, startup_scene relative path и assets [{id UUID,path}]. Scene: schema_version=4, id UUID, name, entities, optional gameplay/null. Entity: id UUID, name, optional parent UUID/null, transform, optional sprite/null, optional collider/null, optional trigger/null. Перечисления сохраняют порядок; IDs не выводятся из путей, внутреннего ECS allocator пока нет. Manifest остаётся version-1; scene versions 1–4 читаются, gameplay требует >=2, collider требует 3, trigger требует 4 (M3-06/M3-07).

Transform: translation [x,y,z] в метрах, quaternion rotation [x,y,z,w], scale [x,y,z]; right-handed, +Y вверх, 2D XY, +Z к наблюдателю. WorldTransform не сериализуется; world matrices и sprite world corners вычисляет `luxury-runtime` из authoring graph. Sprite: texture asset UUID, size [width,height] в метрах, tint linear RGBA [0,1]. Collider: local AABB half_extents [x,y] в метрах, центрированный на origin entity; world bounds — консервативный AABB трансформированного box, поэтому rotation/scale могут его увеличить. Trigger: `kind` (`goal`/`hazard`) и тот же local AABB; trigger не блокирует движение. Velocity остаётся runtime API и не входит в JSON; authored gameplay ограничен player UUID, move_speed и camera (см. ниже), structs закрыты `deny_unknown_fields`. PNG sample sRGB, 8x8 checker создан [stdlib генератором](../../tools/generate-checker.py), не скачан. PNG decode и static sprite rendering реализованы в M2-02 через `--project <root>`; `--validate-project` по-прежнему только metadata/documents.

Limits v4:
- Manifest <=64 KiB, scene <=1 MiB; лимит проверяется до JSON parse и при ограниченном file read.
- <=256 assets, <=4096 entities; имена 1..128 UTF-8 bytes, не whitespace-only по str::trim, без Unicode control chars по char::is_control. Пробелы/Unicode spelling не trim/normalize.
- Non-nil UUID, no duplicate IDs, ссылки parent/texture существуют, parent cycles/self-parent отвергаются итеративно без recursive stack. Gameplay player/camera ссылаются на существующие entity; camera entity может совпадать с player.
- Scene schema_version только 1, 2, 3 или 4; gameplay допускается при версии >=2, collider — при >=3, trigger — только при версии 4; иначе отказ. Версия 5+ отвергается; неизвестные поля отвергаются.
- Translation finite abs<=1e6; scale finite 0<value<=1e4 (включая положительные f32 subnormal); quaternion norm вычисляется в f64 над stored f32, abs(norm-1)<=1e-3; sprite size finite 0<value<=1e4; tint finite [0,1]; collider/trigger half_extents finite [1e-3,1e6]. Данные не clamp/normalize молча. Общие validate_name/Transform::validate используются document validation и доступны для будущего gateway; это не wire parser.
- Gameplay move_speed finite (0,1e6] m/s; camera vertical_span finite [0.1,1000] m. Это те же runtime-пределы Controller/Camera2D, но authored values не переписываются. `sprint_multiplier` finite [1,10] — additive поле (ADR-019): отсутствует в старых документах и читается как `1.0` (спринта нет), поэтому schema_version не меняется; значение вне диапазона отвергается при загрузке с именем поля в диагностике.
- Любой trigger требует authored gameplay и collider у player; player не может сам нести trigger. Иначе документ отвергается до runtime projection.
- Paths <=240 UTF-8 bytes, только relative '/' components, no traversal/dot/empty, backslash, colon/ADS/URI, control/wildcard, trailing-dot/space или Windows device names. Unicode поддерживается.
- Source files должны существовать и быть regular <=16 MiB. Validator не декодирует. `--project` читает только referenced textures, явно PNG (не по расширению/guess), dimensions1..2048; strict retained RGBA<=64MiB, decoder allocation budget64MiB best-effort (не hard RSS quota), одна texture на asset UUID. Scene crate отдаёт decoded texture catalog; painter-order world quads строит runtime и отклоняет corners вне finite +/-1e9. Hash/cooked cache/provenance ещё нет.
- Наблюдаемые symlink/junction/reparse points в пути отвергаются, canonical containment проверяется. **TOCTOU против hostile concurrent writer и hardlink identity не решены**; не использовать как security sandbox или MCP file boundary. Trusted/quiescent local project only.

## Immutable metadata query M2-03

[SceneSnapshot](../../crates/luxury-scene/src/query.rs) потребляет `LoadedProject`, повторно валидирует и владеет приватной scene. Entity lookup по persistent UUID, flat listing All/Roots/непосредственные Children(UUID). Один sorted index: UUID ascending для queries, исходный Vec/painter order не меняется. Страницы 1..200, default50; unknown UUID/parent, offset>total и неверный limit — явная ошибка. offset==total — пустой конец. Borrowed allowlisted EntityView: entity_id, parent_id, name, local_transform; без asset paths, PNG bytes, raw component dump или mutable world.

Внутрипроцессный opaque PageCursor связан с **конкретным snapshot + filter + limit**, не сериализуется. Новая загрузка даже идентичного файла отвергает старый cursor через CursorExpired; snapshot не Clone, mutable getters/reload отсутствуют. Это не document revision, session UUID или grant. Read-only MCP host имеет отдельный wire cursor: opaque UUID token, bound к immutable snapshot/filter/limit, one-shot registry; он не сериализует этот in-process PageCursor и не доказывает authoring revision semantics.

```powershell
./target/debug/luxury-player.exe --query-project ./samples/sprite-project
./target/debug/luxury-player.exe --query-project ./samples/sprite-project --offset 0 --limit 2
./target/debug/luxury-player.exe --query-project ./samples/sprite-project --entity c72ed443-2b46-44ed-aab3-855b1a8f6b5c
```

[CLI](../../apps/player/src/query_cli.rs): one-shot JSON format `luxury-scene-query-v1`, provenance `untrusted-project-data`, project_id/scene_id + result. List result: order/offset/limit/total/next_offset/items. Entity mode несовместим даже с явно переданными default offset/limit. Root выбирает локальный вызывающий, никаких path/tool args от MCP нет. Каждый invocation **заново читает документы**: next_offset не consistent cursor между запусками, при внешней записи возможны пропуски/повторы. Для согласованного обхода в одном процессе использовать SceneSnapshot::list с PageCursor.

Полный JSON envelope + newline ограничен 256KiB через capped serializer sink **до stdout**; overflow возвращает ошибку без частичного JSON (не автоматическое усечение). Предел проверяется по UTF-8 bytes с escaping, не по символам. Транспортный сбой самого stdout всё же может дать неполный вывод, клиент обязан проверить exit status/JSON. Project strings — только недоверенные данные. Load errors этого режима не выводят root/сырые parser fragments, подробный локальный validator остаётся отдельной командой. Metadata query не декодирует PNG и не читает/исполняет scripts, не создаёт files/cache и не инициализирует окно/GPU; существование asset по-прежнему проверяет общий loader.

Это **не** полный MCP wire API/gateway, не ECS, не authoring write path и не race-free file boundary. С M2-06 локальный snapshot публикуется через read-only MCP host (`host.info`/`scene.list`/`entity.get`) с отдельными wire DTO/envelope/UUID rules; local EntityView по-прежнему сериализует document `rotation`, а не wire `rotation_xyzw`, и не должен использоваться вместо adapter mapper. MCP host не даёт mutations/save/undo. [Process acceptance test](../../apps/player/tests/query_cli.rs) обходит три страницы вне checkout с Unicode path/unrelated CWD/corrupt PNG, сравнивает все fixture file bytes до/после, проверяет allowlisted JSON и sanitized errors. Нет заявления о защите от hostile concurrent writers.

## Read-only MCP stdio host M2-06

```powershell
./target/debug/luxury-player.exe --mcp-stdio --project ./samples/sprite-project
```

[luxury-mcp](../../crates/luxury-mcp/src/host/mod.rs) запускает MCP 2025-11-25 stdio host (`rmcp 3.11.0`) без окна, GPU и PNG decode. До любого protocol output берётся `ProjectOwner` и immutable `SceneSnapshot`; EOF stdin завершает runtime и освобождает owner. stdout — только MCP frames, startup/stop events — stderr. Ровно три read tools: `host.info`, `scene.list` (UUID order, parent nullable/absent, page 1..200 default50, one-shot opaque cursor bound to snapshot/filter/limit), `entity.get`. Wire entity — `entity_id/parent_id/name/local_transform{translation,rotation_xyzw,scale}`; envelope `contract_version:"0"`, errors bounded ≤512 chars без root paths.

`--mcp-stdio` требует `--project` и несовместим с `--smoke`, `--backend`, `--validate-project`, `--query-project`, `--check-owner`; неверная комбинация отвергается до GPU/host. Второй owner получает `PROJECT_BUSY`; другие OS fail closed. Не реализованы mutations, grants, assets/diagnostics/jobs, save/undo, editor host и MCP security gate. [Wire contract](../mcp/SPEC.md), [threat model](../mcp/SECURITY.md), [process test](../../apps/player/tests/mcp_stdio.rs).

## Cooperative owner lock M2-04

[ProjectOwner](../../crates/luxury-scene/src/owner.rs) — отдельный std-only guard: `try_acquire(root)` до чтения документов, затем `load_snapshot()`. Будущий authoring host обязан держать guard весь lifetime; возвращённый owned SceneSnapshot может пережить guard и **не является ownership lease**. Existing validator/query API не получают lock и остаются quiescent read-only inspection, не authoring modes.

На Windows guard держит directory handle и regular sentinel `.luxury-owner.lock` без FILE_SHARE_DELETE, с OPEN_REPARSE_POINT; directory также BACKUP_SEMANTICS. Неблокирующий `File::try_lock` различает Busy и прочие I/O ошибки, без unlocked fallback. Sentinel создаётся при необходимости, никогда не truncate/delete, contents/PID/mtime не используются. Drop/crash закрывает handles; никакого PID-based takeover. Тот же filesystem root по dot/case alias конфликтует, отдельная копия с тем же project GUID независима. Одновременное создание root/sentinel внешними writer, ancestor substitution и hardlink identities не объявляются защищёнными.

Чтение документов и sentinel после capture идёт через один retained root capability (`cap-std`/`cap-fs-ext4.0.3`), не через повторный ambient path resolve: промежуточные компоненты открываются nofollow, Windows reparse attributes (включая junction) проверяются по открытому handle, final open read-only nofollow, лимиты manifest/scene/asset сохраняются. Это уменьшает path-replacement TOCTOU, но не является process sandbox: открытые bytes могут измениться, несколько документов не читаются транзакционно, hardlinks/volume identity/mapped network drive не проверяются. Path-based CLI loader по-прежнему документирован как quiescent inspection без hostile-writer гарантий. [Тесты capability](../../crates/luxury-scene/src/capability.rs) и Windows process tests не заменяют MCP §4 acceptance.

```powershell
./target/debug/luxury-player.exe --check-owner ./samples/sprite-project
```

Это **моментальный** acquire + metadata validation + release при возврате, а не host/daemon/readiness для следующего запуска. Может создать только служебный sentinel; не переписывает project documents, не decode PNG/execute scripts/init GPU. Success stdout содержит только event/IDs/count/`ownership=momentary-check`; failure nonzero, пустой stdout, sanitized `PROJECT_BUSY`, `PROJECT_OWNER_IO`, `PROJECT_OWNER_UNSUPPORTED` или `PROJECT_LOAD_FAILED` в stderr. Парсинг закрытый: ровно один root, нельзя смешивать режимы/flags.

Scope: проверенные local Windows/NTFS fixtures, trusted/quiescent root. Другие OS возвращают Unsupported, UNC отвергается. **Mapped network drive не обнаруживается** проверкой Windows prefix: выбор реально локальной проверенной FS — предусловие вызывающего, не обещание automatic network detection. Нет handle-relative IO, race-free sandbox, stable volume/file-ID verification, authoring mutations или MCP security acceptance. Нельзя поднимать недоверенный MCP host только на основании этого guard.

[Process/handle acceptance](../../crates/luxury-scene/tests/owner_lock.rs): second process/same-process independent handles, dot/case aliases, busy-before-corrupt-load, independent root with same GUID, normal EOF/drop/kill+wait, noninheritance while direct child lives, root/sentinel rename denial, stale sentinel preserved, invalid roots/sentinel shape/load failure release. [Junction negatives](../../crates/luxury-scene/tests/owner_reparse.rs) проверяют observed root/ancestor/sentinel reparse отказ без записи в target. [CLI acceptance](../../apps/player/tests/owner_cli.rs): Unicode/spaces/unrelated CWD, corrupt PNG без decode, source bytes/script marker unchanged, sanitized failures. Shared [test runner](../../apps/player/tests/common/mod.rs) для всех CLI tests: owned Child cleanup, concurrent bounded stdout/stderr, 10s deadline; hold helper test-only с parent8s READY timeout и отдельным15s post-READY holding deadline, не публичный daemon flag.

## 2D presentation M2-02/M3-05

Parent transforms композиционно `world = parent_world * local`, local=`T*R*S`; accepted near-unit quaternion нормализуется только для вычисления матрицы, serialized input не переписывается. Матрицы/координаты углов проверяются на finite/abs<=1e9. Итеративный graph walk без recursive4096 stack. Выход — compact world corners BL/BR/TR/TL, texture index и linear tint, не ECS.

Renderer получает decoded RGBA+quads без scene IDs/IO/serde. Camera — orthographic world-space center + vertical span (default center (0,0), span 6 m); horizontal extent = span*aspect, +Y up, observer+Z, XY projection игнорирует Z. При `--project` стартовый кадр берёт authored camera view, если gameplay определён, и native loop далее обновляет camera uniform и bounds vertex stream каждый кадр. Порядок entity из массива — painter order, last on top. Все PNG трактуются как sRGB (ICC/gamma color management пока нет), RGB→linear sampling, nearest/clamp, straight-alpha blend; sRGB surface required. Ни depth, ни texture atlas/batching/culling/mipmaps, ни runtime follow/look-ahead/rotation camera нет. Максимум 4096 draws; textures загружаются только при init/resume, vertex buffer фиксированного bound переписывается через `set_sprite_quads` (camera uniform также per frame, shader вычитает center). CPU RGBA сохраняется для GPU recreation; GPU upload ещё одна копия и не входит в CPU 64 MiB quota.

Шейдер встроен при сборке, не читается из project. Ошибка decode/transform прекращает запуск до окна/GPU; ошибка CPU upload validation не заменяет предыдущий batch. GPU device/validation errors terminal. Hot reload не реализован и last-good поведение при reload не заявляется.

## Authored gameplay M3-04

Необязательный top-level блок scene schema 2:

```json
{
  "gameplay": {
    "player": "c72ed443-2b46-44ed-aab3-855b1a8f6b5c",
    "move_speed": 3.0,
    "camera": {
      "entity": "c72ed443-2b46-44ed-aab3-855b1a8f6b5c",
      "vertical_span": 6.0
    }
  }
}
```

`player` — единственная entity, которой runtime приписывает Controller; `move_speed` задаёт локальную XY-скорость в m/s. `sprint_multiplier` (default `1.0`) применяется к `move_speed` только пока во input snapshot удерживается флаг sprint (`MoveInput::from_digital_sprint`); ось не меняется, поэтому направление и коллизии не затрагиваются. Спринт — первая механика, добавленная по ADR-019 как Rust-only правило с данными в сцене. Camera entity может совпадать с player. Нет authored input bindings, animation, follow offset, rotation/flip камеры или нескольких игроков: это минимальная проводка первого playable-среза, не component system. Collision описывается отдельным optional collider (schema 3), не блоком gameplay.

`RuntimeWorld::from_project`/`from_documents` после повторной validation прикрепляет Controller/Camera2D/Collider/Trigger и делает authored camera активной; прямой runtime API остаётся доступен для тестов. `--simulate-project --project <root>` — CPU-only фиксированный harness: 120 шагов по 10 ms, digital right input, без окна/GPU/устройств/записи. Он проверяет, что displacement равен `move_speed*1.2 s` (tolerance 1e-3) и camera center следует за player world position, затем печатает только event/UUID/числа. `--runtime-smoke` остаётся projection smoke без шагов. `--simulate-game --project samples/collect-project` — отдельный CPU-only acceptance: двигает player вправо до победы (не более 600 ticks), проверяет `status=won`/все цели, заморозку tick/position после победы и `restart_game()` (authored transforms/triggers, `goals=0`, `tick=0`, input zero). В обычном `--project` native loop снимает физические WASD/стрелки, ограничивает elapsed 100 ms, исполняет до 8 ticks по 10 ms, обновляет camera/sprite quads и поддерживает `P` pause/`R` restart; `PlaySession` не исполняет ticks в paused/terminal state и не догоняет время после unpause. HUD data model (`GameHud`/`PlayHud`) и переходы публикуются только как `event=game_*` stderr-диагностика; текстового HUD/overlay нет, поэтому этот режим не является finished playable game. Window/GPU path реализован, но в текущей среде не исполнялся. Camera follow-offset и audio отсутствуют.

## AABB collision M3-06

Optional per-entity collider доступен только в scene schema 3:

```json
{ "collider": { "half_extents": [0.5, 0.5] } }
```

`half_extents` задаёт local AABB, центрированный на origin entity. Runtime строит консервативные world bounds по четырём transformed corners, поэтому rotation и scale могут только увеличить AABB. Публичные запросы: `collider(id)`, `collider_bounds(id)` (`[min_xy,max_xy]`, unknown UUID — ошибка, entity без collider — `None`) и `colliding_pairs()` (sorted persistent-ID pairs; касающиеся грани не считаются overlap). `step()` разрешает движение только authored player с collider против всех остальных collider entities: axis-separated sweep сначала X, затем Y по уже сдвинутому X, поэтому стена останавливает движение и позволяет скользить вдоль неё; большая delta не туннелирует. Уже перекрытое стартовое состояние не выталкивается (движение в стену блокируется), non-root player collider отвергается при projection. Нет collision layers, collision response/impulse, push-out, нескольких controller или разрешения движения прочих velocity entities; obstacles считаются статическими на момент tick. Sample обновлён на schema 3 с player collider `[0.5,0.5]` при sprite 2×2; его straight path не содержит препятствий, поэтому `--simulate-project` по-прежнему проходит 3.6 m.

## Goal/hazard rules M3-07

Optional per-entity trigger доступен только в scene schema 4:

```json
{ "trigger": { "kind": "goal", "half_extents": [0.5, 0.5] } }
```

`kind` — `goal` или `hazard`; `half_extents` использует ту же local AABB семантику, что collider (finite `[1e-3,1e6]`, conservative world bounds). Trigger не участвует в collision response. Runtime хранит активность каждого trigger; collected goal становится inactive, hazard остаётся active до restart. Публичные запросы: `trigger(id)`, `trigger_active(id)` (`None` для unknown/без trigger), `game_status()` (`Playing`/`Won`/`Lost`), `goals_total()`, `goals_collected()`, `goals_remaining()`, `restart_game()`. `RuntimeRunner::restart_game()` дополнительно сбрасывает накопленный wall-clock remainder.

На каждом шаге после collision sweep и prospective world matrices runtime проверяет player AABB против active trigger AABB. Касание граней не срабатывает. Hazard имеет приоритет: одновременное пересечение goal и hazard даёт `Lost` и не собирает goal. Победа — только когда собраны все authored goals (`goals_total > 0`); без goals игра не может быть выиграна. После `Won`/`Lost` `step()` заморожен: tick, transforms и счётчики не меняются до restart. Restart восстанавливает все authored local transforms и triggers, удаляет runtime Velocity у всех entity, обнуляет input, goals, tick и статус; контроллер и active camera сохраняются. Это не reload документа и не save/undo.

Sample `samples/collect-project` содержит player collider, две green goal-зоны на прямой и red hazard вне прямой; `--simulate-game` CPU-проверяет victory, заморозку и restart без GPU/окна. **Sample `samples/cube3d-project` (M7-05)** — manifest schema 1 + сцена schema 5 с `scene3d`: Player (dynamic box), Floor, Wall за целью, Goal на x=4, speed 4, gravity 9.81, camera; ассетов нет. `--simulate-game3d --project samples/cube3d-project` — CPU-only acceptance того же бинарника: `load_project` → `World3D::from_scene` → ходьба +x до terminal → `Won`/все цели/заморозка AABB+tick → `restart_game()` в authored-позицию; печатает только `event=game3d_simulation_complete …`. Отказ: `requires scene3d; use schema_version 5` для 2D-проекта. Это симуляция, **не рендер**: окно/3D-проход в renderer отсутствует. Чтение 3D (M7-06): `--query-project <root> --scene3d summary|bodies|triggers [--offset N --limit 1..200]` — тот же envelope/provenance/256 KiB budget, UUID-порядок, allowlist-поля; 2D-проект → отказ `no scene3d; use schema_version 5`. MCP: read-only tool `scene3d.list` (см. [SPEC](../mcp/SPEC.md) §5). Unit tests runtime покрывают collection, win, hazard precedence, terminal freeze, unknown trigger и restart; scene tests — schema gate, отсутствие gameplay/collider player, player trigger и bounds. HUD data model и pause/restart keys проверены unit-тестами native session, но rendered HUD, sounds, score/time, multiple players, moving triggers и trigger layers не реализованы.

## Round-trip и совместимость

Числа scene/manifest разбираются непосредственно в f32, semantic validation проверяет полученное значение. Tiny translation может округлиться до signed zero; positive scale underflow→zero отклоняется. Сериализация сохраняет stored f32 round-trip, не точную десятичную запись; например1000000.01 может округлиться до1e6 и пройти local validation. Будущий wire parser имеет отдельно описанный decoded-f64 admission до conversion, не меняющий этот document contract.

Прямой serde decode closed structs отвергает неизвестные/дублированные JSON fields и syntax errors. Unknown components, scene schema_version вне 1..=4, gameplay при версии 1, collider при версии <3 и trigger при версии <4 приводят к отказу, не silently drop. serde_json recursion guard остаётся включённым. Сериализация проверяет документ перед JSON encoding; проверка round-trip сохраняет значения/UUID/порядок, не original whitespace.

Это четвёртый versioned scene формат: schema 1 (без gameplay), schema 2 (gameplay) и schema 3 (collider) остаются читаемыми, schema 4 добавляет optional per-entity trigger. **Schema 5 (M7-04, additive) добавляет верхнеуровневый `scene3d: Option<Scene3D>`** — authored 3D-мир: `bodies` (world-aligned boxes: `id, name, half_extents, center, dynamic`), `triggers` (`kind` goal/hazard, `half_extents, center`), `character` (UUID dynamic-тела), `speed`, `gravity`, optional `camera` (`fov_y, near, far, eye, forward, up`). Документ **либо 2D, либо 3D**: `scene3d` вместе с непустыми `entities` или `gameplay` отвергается. Валидация — те же пределы, что runtime (1..=4096, уникальные ID между телами и триггерами, dynamic character, конечные положительные extents, координаты ±1e9, speed (0,1e6], gravity [0,1e6], fov (0,179), far > near). Migration 1–4 → 5 не требуется: поле отсутствует в старых файлах и читается как `null`; чтобы задать 3D, выставьте `schema_version: 5` и заполните `scene3d`. Автоматической миграции нет. [`to_json`](../../crates/luxury-scene/src/document/mod.rs) возвращает bytes в памяти и сам проект не меняет. С M4-01 запись идёт только через [command gateway](../../crates/luxury-scene/src/gateway/mod.rs): staged atomic save одного startup-документа с SHA-256-проверкой внешних изменений и отказом hardlink, bounded undo/redo и idempotency. Save не меняет `schema_version` и не переносит play-state в authoring. Требования [MCP safety](../mcp/SECURITY.md) остаются частично непроверенными; write tools пока не экспонированы.
