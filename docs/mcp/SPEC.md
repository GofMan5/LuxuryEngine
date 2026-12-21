# LuxuryEngine MCP — проект контракта v0

**Статус: контракт реализован частично.** `luxury-mcp` — read-only MCP stdio host с пятью tools: `host.info`, `scene.list`, `scene3d.list`, `entity.get`, `assets.list`. Реализованы MCP 2025-11-25 handshake, закрытые input/output schemas, envelope, bounded cursor и capability-relative snapshot на Windows. Write tools, grants/session mutations, jobs, diagnostics, assets и undo **через MCP не экспонированы**; полный v0 ниже остаётся нормативной целью. С M4-01 в `luxury-scene` существует [engine-owned command gateway](../../crates/luxury-scene/src/gateway/mod.rs) с revision, atomic batch, undo/redo, idempotency и защищённым single-document save; его использует внутрипроцессный MCP-адаптер. Публичный stdio не выдаёт write grants; editor UI ещё не подключён. Реализованный срез отмечен в §5 и §9; запуск — `luxury-player --mcp-stdio --project <root>`.

Связанные документы: [архитектура](../architecture/ARCHITECTURE.md), [roadmap](../project/ROADMAP.md), [правила агентов](../../AGENTS.md), [безопасность](SECURITY.md).

Реализованный CPU `SceneSnapshot`, cooperative `ProjectOwner` и local `--query-project` CLI — основа read-only host. MCP host удерживает owner lock и публикует immutable snapshot, но **не реализует** write/staging path, grants, revision mutations, jobs или ECS. Локальный query CLI по-прежнему отдельный контракт и не является wire API. Capability-relative owner reads (`cap-std`/`cap-fs-ext`: один retained root, component nofollow, reparse attributes по открытому handle) не закрывают [SECURITY §4](SECURITY.md): verified volume/file identity, hardlinks, multi-document consistency, mapped network filesystems и hostile same-account writer остаются нерешёнными. Wire DTO, lexical UUID/schema и number adapter реализованы только для трёх чтений ниже; mutation DTO отсутствуют.

## 1. Граница подсистемы

Фактический Rust workspace сейчас: `luxury-core` (fixed scheduler), `luxury-render`, `luxury-scene` (authoring DTO, bounded loader/query, `ProjectOwner`), `luxury-player` (standalone CPU/GPU player и MCP stdio entry point), `luxury-mcp` (read-only adapter) и headless example. `luxury-assets`, `luxury-platform`, `luxury-runtime`, `apps/editor` и будущие системы ещё отсутствуют. Core не зависит от ECS, окон, GPU или MCP. Runtime не зависит от editor/MCP.

```text
GUI editor ────────────────┐
                          ├─ engine-owned command gateway ─ owner boundary ─ authoring world
MCP stdio → luxury-mcp ────┘                         │
                                          revision / undo / validation
```

MCP — тонкий адаптер: декодировать типизированный запрос, связать с host session/grants, вызвать тот же gateway, сериализовать результат. Он не получает произвольный mutable ECS доступ и не реализует вторую логику редактирования. GUI не обходит validation, revision, undo и очередь. Авторизация учитывает происхождение команды: доверенное действие человека в GUI не превращается в grant для MCP.

Один owner применяет команды последовательно на границе тика; в остановленном editor нужен явный command-drain boundary, не запуск play. Фоновые задачи работают с immutable snapshot и возвращают данные, но не мутируют ECS. Fixed timestep не означает межплатформенный детерминизм.

## 2. Кто владеет проектом и stdio

В v0 один host, одна MCP-сессия и одна открытая authoring scene. Проект/scene выбирает пользователь при запуске host; tools не открывают произвольный другой проект.

| Режим запуска | Владелец и поведение |
| --- | --- |
| `luxury-editor --project <root> --scene <id> --mcp-stdio` | Целевой режим M4: MCP-клиент запускает editor как дочерний процесс. Этот же процесс владеет окном, authoring world, gateway и stdio. Не реализован. |
| `luxury-player --mcp-stdio --project <root>` | Реализованный read-only headless host: separate player process, no window/GPU, no scene override (startup scene проекта), owner lock, immutable snapshot. Не имеет write grants и не управляет уже запущенной игрой. |
| Обычный editor/player без `--mcp-stdio` | MCP выключен; stdio не является скрытым каналом управления. |

**Editor и headless host взаимоисключающие владельцы проекта, а не две копии мира.** Любое открытие проекта для authoring, даже обычным GUI и даже с read-only MCP, берёт один и тот же exclusive OS-backed project lock до загрузки scene. Lock привязан к канонической файловой идентичности project root, а не только к строке пути/GUID; алиасы пути не создают второго owner. Один и тот же механизм используется всеми режимами. Сетевые FS без проверенных lock/atomic-replace гарантий для authoring v0 не поддерживаются.

- Lock занят → отказ запуска `PROJECT_BUSY`, диагностическое сообщение в stderr и nonzero exit; не отбирать lock, не убивать процесс, не переходить к shadow world.
- Lock удерживается открытым OS handle до полного завершения owner. Файл с PID сам по себе не lock; после crash освобождение делает ОС, остаточная metadata не даёт права удалить живой lock. Handle не наследуется сторонними процессами.
- Уже работающий editor без stdio нельзя «подключить» к MCP магией. Пользователь сохраняет/закрывает его и запускает вариант `--mcp-stdio`; headless host не делает attach, forwarding или takeover.
- Не добавлять локальный TCP, named-pipe RPC, daemon/proxy или собственный RPC framing ради attach. Если attach действительно понадобится — отдельное архитектурное решение, стандартный MCP транспорт и новый security review.
- EOF/разрыв stdio прекращает приём команд, отменяет ещё не committed работу и завершает **весь запущенный stdio host**, включая editor. Уже committed изменения не откатываются. Несохранённое состояние не сохраняется молча: политика v0 требует явный `scene.save`; потеря несохранённых изменений при принудительном завершении видима пользователю. GUI показывает, что lifetime принадлежит MCP-клиенту.

## 3. Протокол и capabilities

Совместимый baseline этого проекта — **MCP 2025-11-25**, намеренно не утверждение «последняя версия». `initialize` → согласование версии/capabilities → `notifications/initialized` → работа. Несовместимый клиент отключается; неподдерживаемые возможности не объявляются. Версия контракта LuxuryEngine (`contract_version: "0"`) независима от даты MCP и версии файла scene.

Первый транспорт — только стандартный newline-delimited UTF-8 MCP stdio. stdout занят исключительно MCP; диагностика и startup errors идут в stderr, без секретов. framing, JSON-RPC dispatch, lifecycle и cancellation берутся из SDK, не пишутся заново. SDK зафиксирован: **`rmcp 3.11.0`** (`default-features=false`, features `server`, `transport-io`), Apache-2.0, declared `rust-version = 1.88`; manifests/API проверены в cached source, сборка и process tests прошли на Rust/Cargo 1.99.0 2026-11-21. Protocol versions сужены до `V_2025_11_25`; `initialize` с другой версией отклоняется. rmcp не обеспечивает project byte budgets, duplicate-key rejection или semantic validation — это делает host; `CallToolResult` budget проверяется по фактически сериализованному result с запасом под JSON-RPC wrapper. Другой SDK release или более новый protocol baseline требуют отдельного решения и interoperability test.

Начальные server capabilities: только `tools: {"listChanged": true}`. Каталог фильтруется по доступным host features и grants; изменение прав уведомляет клиента, но каждый вызов всё равно повторно авторизуется. Аннотации `readOnlyHint`/`destructiveHint`/`idempotentHint` описательные, **не механизм доступа**. Нет `sampling`, prompts, elicitation, resources, remote transport, protocol tasks или произвольного MCP experimental RPC. Client roots — подсказка для сужения scope, не разрешение расширить выбранный host root.

## 4. Идентичность, версия, атомарность

- `project_id`, `scene_id`, `entity_id`, `asset_id` — persistent UUID/GUID, нормализованные lowercase `8-4-4-4-12` hex. Числовой `bevy_ecs::Entity`, индекс массива, имя и путь в дереве не являются адресом authoring объекта. UUID nil запрещён. Дубликат persistent ID — ошибка загрузки/создания, не «последний победил».
- `session_id` — новый UUID на каждый запуск owner. Revision не переносится через restart: сравнивается пара `(session_id, revision)`. `revision` — десятичная строка unsigned u64, без ведущих нулей, кроме `"0"`, чтобы не терять точность JSON клиентов. Это document revision, не physics tick.
- Для активной scene любая успешная `apply`/`undo` увеличивает revision ровно на 1; пустые/no-op batch отклоняются как `NO_CHANGE`. При revision `18446744073709551615` новая мутация отклоняется `REVISION_EXHAUSTED` до эффектов; wraparound запрещён. Чтение и save revision не повышают. `persisted_revision` показывает последний успешный save текущей session; dirty — отличие от сохранённого состояния.
- Все мутации требуют точную `expected_revision` и `session_id`. Проверка повторяется owner непосредственно перед commit. Между чтением агента и записью GUI может изменить scene: тогда `REVISION_CONFLICT`, никакого автоматического rebase/retry с новой revision.
- `scene.apply` сначала валидирует **весь** batch (ссылки, типы, hierarchy, лимиты), резервирует undo, затем применяет его целиком на boundary и создаёт одну undo запись. При ошибке любой операции ни одна операция не видима, revision и undo не меняются. Нельзя сначала применить половину ECS изменений и обещать best-effort rollback.
- Операции batch разрешаются последовательно над временным proposed state: можно сослаться на созданный ранее в том же batch entity; forward reference запрещена. Родитель должен принадлежать той же scene, cycle запрещён. Delete v0 разрешён только leaf entity: cascade отсутствует.
- MCP undo — только верхняя запись общего GUI/MCP стека, по `undo_id` и актуальной revision, без selective undo и без MCP redo tool в v0. Editor может иметь redo по roadmap; его действия также проходят gateway и повышают revision. Он атомарно восстанавливает state/IDs и сам повышает revision. MCP может undo только свою верхнюю запись; чужая GUI запись возвращает `UNDO_NOT_ALLOWED`, даже если известен ID. IDs удалённых объектов не переиспользуются в session, кроме восстановления undo. Время жизни undo ограничено host; исчезнувшая запись → `UNDO_EXPIRED`, не частичный откат.
- Authoring и play world раздельны. v0 tools обращаются **только** к authoring, никогда к live simulation. Пока play активен, мутации отклоняются `PLAY_ACTIVE`; чтение явно возвращает authoring snapshot. Перенос play changes обратно — отдельная будущая feature.

### Retry и idempotency

`scene.apply`, `scene.undo`, `scene.save`, `diagnostics.start` требуют `request_key` (UUID). Это не JSON-RPC `id`. Owner атомарно резервирует ключ до начала работы, scoped к session, principal и tool. Ключ хранит digest нормализованных аргументов и terminal receipt либо `job_id`.

Повтор идентичного ключа/аргументов возвращает тот же receipt/job, не делает новый commit/save/job. Повтор с иными аргументами → `IDEMPOTENCY_CONFLICT`. Проверка session и действующих grants происходит и при replay; затем lookup ключа идёт **до** проверки устаревшей revision. Вызов, уже committed, остаётся committed даже после отмены или потери ответа. Повтор во время выполнения возвращает `REQUEST_IN_PROGRESS`, без второго запуска.

Нет обещания exactly-once после crash/restart. Неизвестный outcome после смены session требует повторного чтения и сверки состояния/сохранённого файла человеком; слепой retry новым ключом запрещён для клиента. v0 хранит до 1024 принятых ключей до конца session, без eviction/reuse; заполнение → `IDEMPOTENCY_CAPACITY`, до новых эффектов. Отказы до принятия операции не резервируют ключ.

## 5. Inventory v0: десять tools

Таблицы ниже — нормативная целевая спецификация полного v0. **Сейчас реализован только следующий срез** (M2-06), и он не должен маскироваться под полный контракт:

### Реализованный read-only срез

- `host.info` (`arguments` отсутствуют или `{}`; неизвестные поля отклоняются) → `{contract_version:"0", session_id, project_id, scene_id, owner_mode:"headless", world:"authoring", revision:"0", persisted_revision:"0", dirty:false, grants:["project.read"], features:["scene.read","entity.read"], limits:{...}}`. Session UUID новый на запуск; scene — startup scene проекта. Ревизия постоянна `"0"`, потому что мутаций нет.
- `scene.list` args `{session_id, scene_id, parent_id?, cursor?, limit?}`: `parent_id` отсутствует → все entities; `null` → roots; UUID → direct children. `limit` 1..200 (default 50), иначе `VALIDATION_ERROR`. Input schema закрыта, unknown fields отклоняются. Result `{revision:"0", items:[Entity], next_cursor:string|null}`; порядок — snapshot UUID ascending, не painter order. `Entity = {entity_id, parent_id, name, local_transform:{translation:[3],rotation_xyzw:[4],scale:[3]}}`; document `rotation` переименован в `rotation_xyzw`, asset paths/PNG bytes не публикуются.
- `entity.get` args `{session_id, scene_id, entity_id}` → `{revision:"0", entity:Entity}`. Unknown entity → `NOT_FOUND`; unknown/foreign scene → `NOT_FOUND`; чужой session → `WRONG_SESSION`.
- `scene3d.list` (M7-06, 2026-11-24) args `{session_id, scene_id, kind:"bodies"|"triggers"|"summary", cursor?, limit?}` — чтение authored 3D-сцены (scene schema 5 `scene3d`) через **тот же** gateway boundary и тот же bounded cursor registry, что `scene.list`; отдельного пути к данным нет. Input schema закрыта; `kind` обязателен, неизвестное значение → `VALIDATION_ERROR`. Result `{revision:"0", kind, summary?, items?, next_cursor:string|null}`: `kind:"summary"` → `summary:{character, speed, gravity, body_count, trigger_count, camera:{fov_y, near, far, eye:[3], forward:[3], up:[3]}|null, light:{direction:[3]}|null}` без `items` (`light` — M7-21, schema 6); `kind:"bodies"` → `items:[Body3D]`, `Body3D = {body_id, name, half_extents:[3], center:[3], dynamic, asset:{asset_id, node}|null}` (ключ `asset` присутствует всегда — M7-21); `kind:"triggers"` → `items:[Trigger3D]`, `Trigger3D = {trigger_id, name, kind:"goal"|"hazard", half_extents:[3], center:[3]}`. Порядок — UUID ascending; `limit` 1..200 (default 50). Allowlist: документные поля, которых нет в этих shapes, не публикуются. 2D-документ (нет `scene3d`) → `NOT_FOUND` для любого `kind`, **не** пустая страница. Cursor привязан к `kind` и `limit`: 2D-cursor в `scene3d.list`, 3D-cursor в `scene.list`, другой `kind`/`limit` или повторное использование → `CURSOR_EXPIRED`. `host.info.features` содержит `scene3d.read`.
- `host.info.limits` сообщает только реально действующие значения: `page_items:200`, `response_bytes:1048576`, `request_bytes:262144`, `json_depth:32`, `active_jobs:2`, `queued_jobs:8` (последние два — worker/queue квоты для `diagnostics.start`); остальные поля (`artifact_bytes`, `batch_operations`, `queued_commands`, `undo_entries`, `undo_bytes`, `idempotency_entries`) на публичном read-only stdio остаются `0`. `inflight_requests` и timeout-бюджеты не публикуются, пока host их не измеряет.
- `assets.list` объявлен с 2025-11-25 (раунд 51): `{session_id} + kind? ("texture"|"mesh") + cursor/limit` → `{catalog_revision, items, next_cursor}`; mesh-элемент несёт сводку импортированного glTF (`gltf-2.0-static`, счётчики), **пути никогда не возвращаются** (только имя файла без каталога и расширения); kinds `material|audio|scene` отклоняются closed-enum (`VALIDATION_ERROR`).
- `diagnostics.start`, `jobs.get`, `jobs.cancel` объявлены с 2026-11-29: read-only фоновая проверка `checks: ["scene_integrity"]` над immutable snapshot из `CommandGateway` без исполнения скриптов/игры и без чтения файлов после открытия проекта (`active_jobs: 2`, `queued_jobs: 8`, `retained_jobs: 32`, `job_result_bytes: 8388608`, `retained_job_bytes: 33554432`, `idempotency_entries: 1024`). `jobs.get` возвращает paged findings (с привязанным к `job_id` one-shot cursor) только в terminal state `succeeded`; `jobs.cancel` кооперативно отменяет job, а при shutdown `JobManager` завершает воркеры до освобождения `ProjectOwner`. На публичном stdio по-прежнему не объявлены и не принимаются `scene.apply`, `scene.undo`, `scene.save` (вызов скрытого имени — JSON-RPC error `-32602`, grants ограничены `project.read`).
- Snapshot immutable на весь lifetime host, поэтому cursor не может истечь из-за изменения scene. Cursor — opaque UUID string (36 lowercase chars) в bounded registry на 256 записей; oldest evicted. Cursor one-shot: повторное использование → `CURSOR_EXPIRED`. Continuation обязан сохранить session/scene; если `parent_id` или `limit` переданы, они должны совпасть с исходными, иначе `CURSOR_EXPIRED`. `next_cursor:null` — конец выборки.
- Owner lock берётся до чтения snapshot; второй host/editor получает `PROJECT_BUSY` и nonzero exit. Другие OS fail closed (`PROJECT_OWNER_UNSUPPORTED`). Startup errors идут в stderr, stdout остаётся protocol-only. EOF stdin завершает процесс штатно; отменяемой работы и записи нет.

Таблица полного v0: все перечисленные поля обязательны, кроме помеченных `?`; неизвестные поля отклоняются (`additionalProperties: false`) во **всех вложенных объектах**. Реализация публикует JSON Schema 2020-12 в `tools/list`, в том числе `outputSchema`. `|` означает `oneOf`, `[]` — массив. Defaults применяются до digest idempotency. Объекты `data` имеют только указанные ниже поля.

Общие типы:

| Тип | Определение |
| --- | --- |
| `Id` | UUID по §4; semantic validation обязательно, одного `format` недостаточно. |
| `Rev` | Строка по §4, диапазон `0..18446744073709551615`. |
| `Scope` | `{session_id: Id, scene_id: Id}`; scene должна быть активной в этом host. |
| `Mut` | Поля `Scope` + `{expected_revision: Rev, request_key: Id}`. |
| `Page` | `{cursor?: string, limit?: integer}`; cursor 1..512 символов, default limit 50, диапазон 1..200. |
| `Name` | 1..128 **UTF-8 bytes**, не whitespace-only (`str::trim`), без Unicode control characters (`char::is_control`). Исходные пробелы/Unicode сохраняются; без trim/normalization. JSON Schema minLength1/maxLength128 — лишь внешний предел, byte/control/blank semantic check обязателен. |
| `Translation3` | Ровно 3 конечных JSON number; abs каждой координаты ≤1e6 метров; хранятся как f32. |
| `Scale3` | Ровно 3 конечных JSON number; каждая компонента `0 < value <= 10000`; хранятся как f32. Положительные f32 subnormal допустимы, нулевой/отрицательный scale не поддерживаются. |
| `Transform` | `{translation: Translation3, rotation_xyzw: [number,number,number,number], scale: Scale3}`. Quaternion finite f32; норма вычисляется в f64 после conversion и отличается от 1 не более1e-3. Никакой silent normalization. |
| `Entity` | `{entity_id: Id, parent_id: Id\|null, name: Name, local_transform: Transform}`. Все поля обязательны, включая nullable parent_id. Transform локальный относительно parent; единицы/оси определены архитектурой; 2D использует ту же принятую плоскость. |

### Совместимость document-v1 и wire number policy

Это уточнение ещё не реализованного контракта0, не migration scene schema1. Имена, сохранённые f32 и validation tolerance совпадают с [document-v1](../dev/PROJECT_FORMAT.md). Общие `validate_name` и `Transform::validate` из scene crate — authoring semantics, не transport parser. Нормативный будущий adapter:

1. Bounded request/depth/duplicate-field admission до публикации DTO. JSON numeric token декодируется в **конечный f64**; это не exact decimal/rational token arithmetic. Translation/scale bounds выше проверяются над decoded f64 **до** округления в f32. Погрешность самого f64 decode явно допускается; не обещать совпадение с arbitrary-precision JSON Schema validators.
2. Conversion в f32 с обычным округлением, затем общая semantic validation. Overflow/nonfinite отклоняются; positive scale underflow→0 отклоняется. Tiny translation→signed zero разрешена. Quaternion проверяется только после f32 conversion, finite check прежде f64 norm; иной pre-cast norm не вводится. Нельзя clamp, trim или менять quaternion ради прохождения проверки.
3. Output сериализует shortest round-trip stored f32, не произвольную точность исходного JSON number. Decode output→f32 должен восстановить те же компоненты; проверяются schema bounds и общий validator. Семантические checks идут дополнительно к JSON Schema, а не заменяются `format`/`maxLength`.
4. Отдельный маленький wire mapper явно переименует document `rotation` → `rotation_xyzw`, `id/parent/transform` → `entity_id/parent_id/local_transform`; UUID output canonical lowercase, input lexical check по §4. Не сериализовать local EntityView как wire Entity: его `rotation` и local CLI envelope остаются document-v1. Не раскрывать sprite/asset path в Entity; rename/set_transform обязаны сохранять существующий sprite, create v0 создаёт entity без sprite. Mapper/schema fixtures будут добавлены вместе с реальным адаптером, сейчас их нет.

Document-v1 loader уже разбирает f32 напрямую: например1000000.01 может округлиться до1e6 и пройти local validation. Его поведение не меняется молча ради более строгого wire admission. Дополнительные document limits (4096 entities/256 assets, scene1MiB/manifest64KiB) остаются отдельными load budgets §8. AssetDefinition содержит только id/path: `assets.list` требует настоящий catalog с kind/name/status, нельзя выводить эти значения из расширения или выдумывать ready.

| Tool | Input | `data` успешного результата | Grant |
| --- | --- | --- | --- |
| `host.info` | `{}` | `{contract_version: "0", session_id: Id, project_id: Id, scene_id: Id, owner_mode: "editor"\|"headless", world: "authoring", revision: Rev, persisted_revision: Rev\|null, dirty: boolean, grants: string[], features: string[], limits: object}`. `limits` содержит только именованные числовые бюджеты §8. | `project.read` |
| `scene.list` | `Scope + Page + {parent_id?: Id\|null}` | `{revision: Rev, items: Entity[], next_cursor: string\|null}`. Без parent — все entities, null — root children, ID — непосредственные children. Порядок UUID. | `project.read` |
| `entity.get` | `Scope + {entity_id: Id}` | `{revision: Rev, entity: Entity}`; только allowlisted authoring поля, не reflection dump всех ECS компонентов. | `project.read` |
| `scene3d.list` | `Scope + Page + {kind: "bodies"\|"triggers"\|"summary"}` | `{revision: Rev, kind, summary?: Scene3DSummary, items?: (Body3D\|Trigger3D)[], next_cursor: string\|null}`; authored 3D bodies/triggers в UUID порядке или скалярный summary; 2D-документ → `NOT_FOUND`. | `project.read` |
| `scene.apply` | `Mut + {operations: Operation[]}` | `{revision_before: Rev, revision_after: Rev, undo_id: Id, affected_ids: Id[]}` | `scene.write` (+ `scene.delete` для delete/delete_body3d/delete_trigger3d) |
| `scene.undo` | `Mut + {undo_id: Id}` | `{revision_before: Rev, revision_after: Rev, reverted_undo_id: Id}` | `scene.write` (+ `scene.delete`, если inverse удаляет объекты) |
| `scene.save` | `Mut` | `{revision: Rev, persisted_revision: Rev, content_sha256: string}` | `project.save` |
| `assets.list` | `{session_id: Id} + Page + {kind?: "texture"\|"mesh"\|"material"\|"audio"\|"scene"}` | `{catalog_revision: Rev, items: Asset[], next_cursor: string\|null}`; `Asset={asset_id: Id, kind: enum выше, name: Name, status: "ready"\|"missing"\|"error"}`. | `project.read` |
| `diagnostics.start` | `Scope + {expected_revision: Rev, request_key: Id, checks: ["scene_integrity"]}` | `{job_id: Id, source_revision: Rev, state: "queued"\|"running"\|"succeeded"}`; только immutable metadata validation, не запуск игры/import/scripts. | `project.read` |
| `jobs.get` | `{session_id: Id, job_id: Id} + Page` | `{job_id: Id, source_revision: Rev, state: JobState, progress: integer\|null, items: Diagnostic[], next_cursor: string\|null, error: Error\|null}`; progress 0..100. | `project.read`, собственная session job |
| `jobs.cancel` | `{session_id: Id, job_id: Id}` | `{job_id: Id, state: JobState, cancel_requested: boolean}`; повтор безопасен, не создаёт побочных jobs. | `project.read`, собственная session job |
| `scene.audit` | `Scope` | `{revision: Rev, body_count: int, dynamic_count: int, light_count: int, has_terrain: bool, water_count: int, passed: bool, warnings: string[]}`; аудит бюджетов active `scene3d` (без мутаций; 2D-документ → `UNSUPPORTED`). | `project.read` |
| `terrain.sample_height` | `Scope + {x: number, z: number}` | `{revision: Rev, has_terrain: bool, height_m: number\|null}`; билинейное семплирование высоты террейна `scene3d` в мировых метрах (в пределах [-1e6, 1e6]). | `project.read` |
| `playtest.audit` | `Scope + {waypoints: [number,number,number][]}` | `{revision: Rev, waypoints_tested: int, reachable_count: int, stuck_locations: [number,number,number][]}`; проверка `1..=64` waypoint-позиций относительно статической геометрии `scene3d`. | `project.read` |

`Operation` — строго один из объектов ниже (2D — четыре, 3D — семь, M7-07). Все формы закрыты (`additionalProperties:false`), неизвестное `op` → `VALIDATION_ERROR`.

```text
{op: "create", entity: Entity}
{op: "rename", entity_id: Id, name: Name}
{op: "set_transform", entity_id: Id, local_transform: Transform}
{op: "delete", entity_id: Id}
{op: "create_body3d", body: Body3D}
{op: "set_body3d", body_id: Id, name?: Name, half_extents?: Vec3+, center?: Vec3, dynamic?: bool}
{op: "delete_body3d", body_id: Id}                          — требует scene.delete
{op: "create_trigger3d", trigger: Trigger3D}
{op: "set_trigger3d", trigger_id: Id, name?: Name, kind?: "goal"|"hazard", half_extents?: Vec3+, center?: Vec3}
{op: "delete_trigger3d", trigger_id: Id}                    — требует scene.delete
{op: "set_scene3d", character?: Id, speed?: number, gravity?: number, camera?: Camera3D|null, light?: Light3D|null}
```

`Body3D = {body_id, name, half_extents: Vec3+, center: Vec3, dynamic, asset?: {asset_id: Id, node: int ∈ [0, 65535]}}`, `Trigger3D = {trigger_id, name, kind, half_extents: Vec3+, center}`, `Camera3D = {fov_y ∈ (0,179), near ∈ (0,1e6], far ∈ (near,1e9], eye: Vec3, forward: Vec3≠0, up: Vec3≠0}`, `Vec3+` — три конечных числа > 0, `Vec3` — три конечных числа в ±1e9. `Body3D.asset` (M7-20, 2026-11-25, scene schema 6) — визуальная привязка тела к импортированному glTF-узлу: `asset_id` обязан быть объявлен в манифесте проектом `.gltf`-файлом (иначе `VALIDATION_ERROR`), `node` — индекс узла; тело показывает **узел и всё его поддерево** (узел без собственного меша — контейнер — допустим, если в поддереве есть геометрия; пустое поддерево — ошибка загрузки по имени, M7-23); коллизией остаётся только `half_extents`/`center`. `set_body3d` **перепривязывает меш** (M7-24): `asset` — как `camera`: отсутствует — не меняет, `null` — отвязать, `{asset_id, node}` — привязать; документ schema 5, получивший привязку, записывается в schema 6 (версия не понижается). Привязка к узлу, которого нет в импортированной модели или чьё поддерево пусто, → `VALIDATION_ERROR` (проверяется в gateway **и** при открытии проекта — сохранённый файл с такой привязкой не открывается: `scene3d body … binds node N … which has no geometry to draw`). Объектные поля wire (`asset`, `light`, `camera`, `body`, `trigger`) принимают **только** JSON-объект: голый массив, который serde принял бы как struct-последовательность, → `VALIDATION_ERROR`. Семантика 3D-операций: `set_*` — частичное обновление (отсутствующее поле не меняется); `set_scene3d` на документе **без** `scene3d` открывает блок и требует явных `character`, `speed`, `gravity` (без скрытых дефолтов) и поднимает `schema_version` до текущей `SCENE_SCHEMA_VERSION` (6); тело с `asset` на схеме 5 — gateway тоже поднимает версию, иначе файл не прошёл бы собственную валидацию; документ с 2D `entities`/`gameplay` не может открыть 3D-блок (`VALIDATION_ERROR` — формат запрещает смешивание). Удалить тело-персонаж или сделать его статическим нельзя; ID тел и триггеров — общее пространство (коллизия → `VALIDATION_ERROR`), удалённые ID остаются tombstoned до конца сессии как у 2D. Всё batch-атомарно: невалидный второй шаг откатывает первый; `affected_ids` — ID в порядке операций без дублей. Undo восстанавливает весь `scene3d`-блок целиком (он ограничен 4096 записей и не имеет painter-order), включая возврат к `scene3d: null`. `set_scene3d.camera`: отсутствует — не менять, `null` — убрать, объект — задать. `set_scene3d.light` (M7-21, schema 6) — та же семантика; `Light3D = {direction: Vec3≠0}` — направление распространения света в мировых координатах, нормализуется при загрузке; документ со светом пишется в схеме 6.

UUID для create предлагает клиент, host проверяет отсутствие коллизии/tombstone; операция не заменяет существующий объект. Нет `eval`, arbitrary component patch, script injection, универсального `execute_command` или filesystem tools.

`scene.save` пишет только выбранный scene document в заранее известное host место, без path/overwrite аргументов от клиента. Сериализация проверяется до записи; staging в том же каталоге, затем два отдельных rename. Успешная установка live-файла с подтверждённым flush отмечается receipt. Внешнее изменение файла с прошлого load/save → `FILE_CONFLICT`, не overwrite. Это snapshot persistence, а не отдельная undo мутация: undo изменяет память, для сохранения отката нужен новый save. Перед установкой staging исходный документ переименовывается в `<name>.bak` (одна предыдущая версия, не история). Имя `.bak` зарезервировано для owner: объявленный в манифесте ассет с совпадающим путём (включая вариант регистра) не открывается через owner; уже существующий backup перед заменой должен быть обычным файлом без reparse point и дополнительных жёстких ссылок. Это не проверка всех файловых алиасов или косвенных URI импортера. При ошибке установки saver пытается вернуть исходный документ, только если live отсутствует; если откат не удаётся, `.bak` остаётся кандидатом на явное восстановление. Это порядок изменений имён файлов, а не доказательство сохранности при аварии ОС или питания. Восстановление — только явный `recover_backup` после ошибки загрузки, устанавливающий `.bak` лишь если тот парсится как полная сцена; не autosave, не автоматическое. После двух rename каталог сбрасывается на диск (`FlushFileBuffers` на directory handle с правом записи; на NTFS read-only handle даёт access denied). Если второй rename уже установил новый live-файл, а flush каталога не удался, in-process адаптер возвращает терминальный `SAVE_DURABILITY_UNCONFIRMED` (`retryable:false`). `persisted_revision` и `dirty` отражают установленный live-документ, а не гарантию пережить сбой питания. Повтор того же ключа возвращает тот же исход без записи и без ротации `.bak`; перед новым save клиент сверяет live-файл. Public stdio по-прежнему read-only. Multi-file transaction и гарантии при отказе самого диска (сбой питания, другие ФС) не обещаются.

### Envelope и ошибки

Все tool results содержат объект `structuredContent` следующего вида; `content` включает его сериализованный JSON как один TextContent для совместимости. Бюджет считается для **всего** MCP сообщения с дублированием.

```json
{
  "contract_version": "0",
  "session_id": "871d69bc-07d1-44d6-a420-92c47f1cece4",
  "ok": true,
  "data": {"revision": "12", "persisted_revision": "12", "content_sha256": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"},
  "error": null
}
```

Успех: `ok=true`, `error=null`, data соответствует tool. Ошибка: `ok=false`, `data=null`, `isError=true`; `Error={code: string, message: string, current_revision: Rev|null, retryable: boolean}`, message ≤512 символов без секретов и абсолютных путей. Envelope закрыт; error code — один из перечисленных в этом документе или `VALIDATION_ERROR`, `NOT_FOUND`, `WRONG_SESSION`, `PERMISSION_DENIED`, `UNSUPPORTED`, `RESOURCE_LIMIT`, `QUEUE_FULL`, `TIMEOUT`, `CANCELLED`, `INTERNAL_ERROR`, `CURSOR_EXPIRED`. Отсутствующие/чужие IDs не раскрывают данные другого scope.

JSON-RPC ошибки используются для malformed protocol request/неизвестного method/tool; tool domain/schema/permission/revision ошибки идут как `isError=true`. `retryable` не разрешает менять ключ/revision и не означает «предыдущая попытка не произошла». Неполный ответ/timeout после dispatch — неизвестный outcome до lookup тем же ключом или проверки состояния.

### Примеры вызовов

Чтение (project root/права здесь нельзя передать):

```json
{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"host.info","arguments":{}}}
```

Атомарное создание объекта; session/scene/revision взяты из `host.info`, write grant выдан пользователем через host:

```json
{
  "jsonrpc": "2.0", "id": 2, "method": "tools/call",
  "params": {
    "name": "scene.apply",
    "arguments": {
      "session_id": "871d69bc-07d1-44d6-a420-92c47f1cece4",
      "scene_id": "ba456f67-acd9-4f9b-a098-833ef90ddb5d",
      "expected_revision": "12",
      "request_key": "52624274-b0bd-4b37-afb7-859a3b64001a",
      "operations": [{
        "op": "create",
        "entity": {
          "entity_id": "dc23333b-133c-41c3-a358-858884d09351",
          "parent_id": null,
          "name": "Cube",
          "local_transform": {"translation": [0,0,0], "rotation_xyzw": [0,0,0,1], "scale": [1,1,1]}
        }
      }]
    }
  }
}
```

Успешный receipt сообщает `revision_before:"12"`, `revision_after:"13"` и `undo_id`. Повтор с теми же аргументами и новым JSON-RPC id возвращает тот же receipt. Если первым сработал GUI commit, ответ — `REVISION_CONFLICT` с `current_revision:"13"`, без создания объекта. Для отмены собственного commit вызвать `scene.undo` с полученным `undo_id`, новой `request_key` и актуальной `expected_revision`.

Минимальная JSON Schema для `jobs.cancel` (сокращения таблицы при публикации должны быть развёрнуты):

```json
{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "type": "object",
  "additionalProperties": false,
  "required": ["session_id", "job_id"],
  "properties": {
    "session_id": {"type":"string","format":"uuid","pattern":"^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$"},
    "job_id": {"type":"string","format":"uuid","pattern":"^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$"}
  }
}
```

## 6. Jobs и cancellation

`JobState = queued | running | cancelling | succeeded | failed | cancelled`. `Diagnostic={code:string, severity:"info"|"warning"|"error", entity_id:Id|null, message:string}`; code ≤64 и message ≤512 символов. Диагностика возвращает findings нарушения scene, не исполняет инструкции из имён/metadata.

`diagnostics.start` быстро принимает job и возвращает ID. Это **engine job handle внутри обычного tool result**, не MCP Task и не новый транспорт. Снимок привязан к `source_revision`; изменения scene не делают старый отчёт актуальным. `jobs.get` возвращает paged findings только после terminal state; до него items пусты и cursor null. Terminal findings immutable. Failed job явно указывает error; частичные findings не доказывают полную проверку. Job не меняет authoring world и не создаёт файлы.

`jobs.cancel` кооперативный: queued → cancelled; running → cancelling → cancelled на ближайшей checkpoint. Если завершение выиграло гонку, возвращается succeeded/failed, не ложное cancelled. Отмена не удаляет результат и не является rollback. `notifications/cancelled` SDK отменяет ещё выполняющийся MCP request; после возврата `job_id` для job нужен `jobs.cancel`. Отмена краткой мутации до commit не допускает эффектов; после commit остаётся успешный receipt. `initialize` не отменяется через обычный request cancellation.

Реализовано 2026-11-24 для `scene.apply`/`scene.undo`/`scene.save` в in-process адаптере: [`CommandScope`](../../crates/luxury-scene/src/gateway/mod.rs) передаётся в `*_cancellable`, и gateway наблюдает токен **после** admission (grants, replay, in-flight) и **строго до** commit. Отмена на этом шаге даёт `CANCELLED` с `current_revision`, ничего не меняет и не расходует `request_key`. Порядок важен: replay уже committed команды отменой не перекрывается. **Наблюдаемое поведение SDK (rmcp 3.11.0):** ответ на запрос, который SDK успел отменить, не отправляется (`dropping response for cancelled request`); клиент не получает ни `ok`, ни `CANCELLED` и должен узнать исход последующим чтением (`scene.list`). Для короткой синхронной мутации при отмене в той же записи pipe это подтверждено 8/8 прогонов: commit не происходит. Отмена после ответа на commit не влияет (отдельный транспортный тест). До включения записи это надо учитывать клиенту и отразить в его UI.

Отзыв grants/EOF останавливает новые операции и посылает cancellation доступным jobs. Pending операции перед commit снова проверяют grants. Shutdown обязан дождаться завершения или безопасной остановки worker до освобождения project lock; kill процесса не заявляется как успешная очистка.

## 7. Paging и согласованность чтения

`scene.list`, `scene3d.list`, `assets.list`, `jobs.get` используют opaque cursor, связанный с session, principal, фильтром (для `scene3d.list` — коллекцией `kind`), порядком и source revision/result. Cursor нельзя использовать как путь/offset к произвольной памяти. Cursor одного инструмента/коллекции не принимается другим (`CURSOR_EXPIRED`). Последующие страницы обязаны сохранять исходные фильтры и limit. Изменение scene/catalog между страницами → `CURSOR_EXPIRED`, клиент начинает чтение заново; v0 не хранит бессрочные snapshots для листинга. Job terminal report не меняется. Чужой/поддельный cursor отвергается.

Registry ограничен 256 записями с eviction oldest → `CURSOR_EXPIRED`; токен одноразовый и привязан к ревизии. Повторное использование, неизвестный токен, смена ревизии или несовпадение явно переданных filter/limit → `CURSOR_EXPIRED`; чужой session/scene отклоняется при проверке scope. Если filter/limit опущены при продолжении, берутся из токена. Scope, revision и страница не могут смешивать состояния разных коммитов. Публичный read-only host не меняет сцену; истечение при мутации проверяется внутри адаптера. При превышении response budget host возвращает `RESOURCE_LIMIT`, не усечённую страницу.

Чтение выполняется на согласованном snapshot/boundary, а не во время половины commit. `next_cursor:null` означает конец конкретной выборки, не отсутствие других объектов/прав. Нельзя молча обрезать результаты: уменьшить страницу с продолжением либо вернуть `RESOURCE_LIMIT`, если одна запись не помещается. Никакого автоматически полного dump мира, сырого файла, shader source или секретного environment.

## 8. Плановые admission budgets v0

Это исходные потолки безопасности, **не результаты benchmark**. Host может уменьшить их, клиент — нет; эффективные значения видны в `host.info.limits`. Проверка до выделения/работы, во время decode и на полном сериализованном output.

Реализованный host измеряет и ограничивает `response_bytes` (фактически сериализованный `CallToolResult`, с запасом 4096 bytes под JSON-RPC wrapper), `page_items=200/default50`, а с 2026-11-24 — `request_bytes` и `json_depth` с duplicate-key политикой через [raw-frame admission](../../crates/luxury-mcp/src/admission.rs): reader оборачивает stdin до SDK, кадр длиннее 256 KiB, глубина вложенности >32 или повтор ключа объекта в одном объекте закрывают сессию (EOF для SDK, owner lease освобождается, `event=mcp_admission_refused reason=…` в stderr, exit 0). Несколько кадров в одной записи pipe доставляются целиком. Остальные строки таблицы относятся к будущим mutations/jobs/undo и сейчас не действуют; `host.info` не выдаёт их за реализованные. В текущем исходнике 262144 байта считаются с разделителем LF (и с CR для CRLF); если после 262144 байт LF не встречен, кадр уже не может уложиться в лимит. Ключи сравниваются после JSON-unescape внутри одного объекта: `"a"` и `"\u0061"` дублируют друг друга; Unicode normalization не выполняется. Это политика допуска, не полная JSON-валидация. Новые граничные случаи проверены на Windows процессными тестами с плеером, собранным из текущих исходников напрямую через rustc. Полный Cargo verify и Linux не подтверждены; см. [STATUS](../project/STATUS.md).

| Имя limit | Плановый максимум |
| --- | --- |
| `request_bytes` | 262144 (256 KiB), включая MCP framing; overflow завершает проблемную session без исполнения |
| `response_bytes` | 1048576 (1 MiB), включая content mirror |
| `json_depth` | 32; duplicate JSON keys запрещены |
| `batch_operations` | 1..128, batch encoded ≤ request budget |
| `page_items` | 200, default 50 |
| `queued_commands` | 64; заполнение → QUEUE_FULL, без принятия эффекта |
| `inflight_requests` | 16; owner всё равно один |
| `active_jobs` | 2; queued jobs максимум 8 (`queued_jobs`) |
| `job_timeout_ms` | 30000, cooperative checkpoints; превышение → failed/TIMEOUT, не success |
| `request_timeout_ms` | 10000 для обычных tools; предел до commit, commit receipt обязан оставаться доступным |
| `job_result_bytes` | 8388608 (8 MiB) на job; overflow → failed/RESOURCE_LIMIT |
| `retained_job_bytes` | 33554432 (32 MiB), ≤32 retained jobs (`retained_jobs`); отказ admission, не silent eviction |
| `idempotency_entries` | 1024 на session, без удаления до завершения |
| `undo_entries` / `undo_bytes` | 100 / 16777216 (16 MiB); старые записи могут истечь, batch больше бюджета отклоняется до commit |
| `artifact_bytes` | 0: v0 MCP jobs не генерируют captures/cooked/export files |

Scene load имеет отдельные runtime budgets и не становится безлимитным из-за MCP. Memory/disk/CPU hard isolation процессом здесь не обещается. Save использует проверенный runtime scene persistence с его size/disk budget; `artifact_bytes:0` не запрещает явно разрешённый save scene и не даёт ему безлимитной квоты.

## 9. Этапы и критерии допуска

1. **Выполнено ранее:** minimum headless core bootstrap без MCP.
2. **M2, read-only subset — частично реализовано (2026-11-21):** стабильные IDs, scene format/load, immutable query snapshot, owner lock и bounded snapshots готовы. Headless `luxury-player --mcp-stdio --project <root>` публикует **четыре** tools: `host.info`, `scene.list`, `scene3d.list` (M7-06), `entity.get`. `assets.list`, `diagnostics.start`, `jobs.get`, `jobs.cancel` **отложены**, пока нет реального asset catalog, diagnostic worker и job manager; они не объявлены и не заглушены фиктивными данными. Никаких `scene.apply`, `scene.undo`, `scene.save` или write grants. Undo не prerequisite чтения; editor не требуется.
3. **M4, полный MCP v0 (не завершён):** общий GUI/MCP mutation gateway, revision/atomic batch/undo, persistence conflict tests и разделение authoring/play. Backend gateway появился в M4-01. Внутрипроцессный адаптер проверяет DTO, grants и отвечает через этот gateway, но публичный stdio не выдаёт write grants и не принимает write tools. Editor host не подключён. Добавляются три write tools, всего десять. Stdio opt-in, read-only default, grants/quotas, schema fixtures и real-client smoke обязательны на обоих этапах. Не объявлять tool, если backing feature ещё отсутствует.
4. **Позже по отдельной задаче:** безопасный import preview/commit, render capture с resource links и отдельными artifact budgets, play controls, cook/export jobs. Требуются format allowlists, budget tests и security review до экспозиции.
5. **Не входит:** сеть/remote/attach, произвольное выполнение скриптов, shell/install, collaboration/multiple writers, hot plugin ABI, универсальная ECS reflection. Стандартные MCP Tasks оценивать лишь при реальной потребности/совместимости клиентов, не добавлять второй job manager заранее.

Минимальные проверяемые acceptance tests будущей реализации:

Проверено для read-only среза 2026-11-24 unit/process tests: real process `initialize`/`tools/list`/`tools/call` через stdin/stdout; stdout содержит только MCP framing; `initialize` с другой protocol version получает fallback **2025-11-25**, а не неизвестную версию; ровно четыре tools с закрытыми схемами (три — baseline 2026-11-24, `scene3d.list` добавлен в M7-06 с process-тестом paging/kind-bound cursor/`NOT_FOUND` на 2D-проекте); wrong session/limit вне диапазона/unknown tool и oversized result дают ожидаемые ошибки без паники; cursor page/expiry/eviction проверены unit tests; второй owner получает `PROJECT_BUSY`; EOF завершает процесс с exit 0 и без protocol output в stderr. Raw admission: oversized/deep/duplicate-key кадры завершают процесс с exit 0, диагностикой в stderr и освобождённым owner lock; три кадра в одной записи pipe получают все три ответа (порядок ответов не фиксирован — SDK обрабатывает конкурентно). Не проверены и остаются открытыми: mutations/grants/jobs/save/undo через публичный stdio, GUI concurrency, paging при реальном изменении scene, traversal/hardlink adversarial cases, cancel длинных операций, Linux. Owner lease при disconnect проверен транспортным тестом на реальном SDK-цикле (in-process адаптер): после ответа на commit lease остаётся занятым, пока сервис жив, и освобождается только после завершения shutdown (SPEC §6, последовательность, не тайминг). Отдельный тайминг-сценарий «EOF во время ещё выполняющегося handler» не доказан измерением; из владения `Arc<gateway>` сервисом следует, что lease не может освободиться раньше handler. In-flight replay проверен транспортным тестом на реальном SDK-цикле: четыре одинаковых `scene.apply` (одинаковый `request_key`, разные ids) одной записью дают один commit и четыре одинаковых receipt; с разными ключами те же запросы корректно получают `REVISION_CONFLICT`. `REQUEST_INPROGRESS` через SDK недостижим, потому что host держит один gateway lock на всё время команды без `await` между `begin` и `finish`.

- SDK client initialize/list/call через реальные stdin/stdout; stdout не содержит логов. Несовместимая версия не начинает работу.
- Read-only session отказывает всем mutations, прямой вызов скрытого tool также отказывает; forged grant аргумент не принимается.
- Один batch с валидной первой и неверной второй операцией оставляет byte-equivalent snapshot/revision/undo; успешный batch + undo восстанавливает содержимое и IDs.
- GUI commit между read и MCP apply → conflict; повтор request_key после потери ответа не создаёт второй объект; изменённый payload с тем же ключом отклоняется.
- Concurrent editor/headless открытия, включая alias пути, дают ровно одного owner; обычный editor без stdio также блокирует headless. Crash освобождает OS lock, живой owner не вытесняется.
- Save failure до replace сохраняет прошлый файл; external edit даёт FILE_CONFLICT. Restart делает старую session недействительной.
- Paging при revision change даёт CURSOR_EXPIRED; переполнение batch/queue/results и JSON depth не приводит к эффектам/неограниченным allocations.
- Cancel до/после commit, jobs completion race, grant revoke и EOF проверяются отдельно. Для stdio editor проверить выход процесса, окно и судьбу unsaved state на Windows.
- Traversal, symlink/junction swaps, hardlink alias и malicious metadata cases из [модели угроз](SECURITY.md).

Проверенная часть относится только к read-only срезу (§5) и к backend gateway M4-01 (unit/integration tests в `luxury-scene`). Пункты про MCP write tools/jobs/GUI/editor, а также traversal/hardlink adversarial matrix и Linux **не выполнены** как acceptance полного контракта: write tools не экспонированы, security gate не пройден. JSON примеры и ссылки могут проверяться как документация, но не заменяют transport/ownership/security tests. Не переносить успех трёх чтений или gateway unit tests на полный MCP.

## 10. Источники и выбор baseline

Официальные страницы получены 2026-11-16. Нормативный wire baseline выбран явно; не копировать текущий `main` SDK как pinned dependency. Context7 использован для поиска `rmcp` API; решения сверены с официальными источниками:

- [MCP 2025-11-25: transports](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports) — stdio subprocess, UTF-8/newlines, stdout только протокол.
- [Lifecycle](https://modelcontextprotocol.io/specification/2025-11-25/basic/lifecycle) — initialize, negotiation, shutdown, timeouts.
- [Tools](https://modelcontextprotocol.io/specification/2025-11-25/server/tools) — schema, structuredContent, error channels, annotations.
- [Cancellation](https://modelcontextprotocol.io/specification/2025-11-25/basic/utilities/cancellation) — request cancellation не rollback.
- [Roots](https://modelcontextprotocol.io/specification/2025-11-25/client/roots) — client-provided root metadata и validation.
- [Официальный Rust SDK](https://github.com/modelcontextprotocol/rust-sdk), [rmcp stdio API](https://docs.rs/rmcp/latest/rmcp/transport/io/fn.stdio.html). В проекте закреплён и собран `rmcp 3.11.0` (Apache-2.0, declared MSRV 1.88, features `server`/`transport-io`); это проверено по cached source и сборкой, не по README. README SDK упоминает более новый protocol 2026-07-28; baseline проекта остаётся 2025-11-25, более новая версия не выбирается: negotiation ограничен `V_2025_11_25` и отвечает baseline. Межверсионная совместимость и другой SDK release не проверены.

Ownership, GUID/revision, grants, budgets, undo и engine job policy — решения LuxuryEngine, а не гарантии, предоставляемые MCP или `rmcp` автоматически.
