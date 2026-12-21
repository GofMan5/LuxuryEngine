# Quickstart для внешней команды

> Пошаговый путь от шаблона проекта до проверки сцены и запуска standalone `luxury-player`. Документ отражает фактически реализованный текущий стек и явно помечает открытые границы (нативное окно редактора, Linux-стенд и release-подпись).

## 1. Подготовка и проверка проекта

Скопируйте любой из готовых шаблонов вне checkout (или работайте с локальной копией):
- 2D sprite scene: [samples/sprite-project](../../samples/sprite-project/luxury.project.json)
- 2D играбельный Collect: [samples/collect-project](../../samples/collect-project/luxury.project.json)
- 3D играбельный Cube3D: [samples/cube3d-project](../../samples/cube3d-project/luxury.project.json)
- 3D glTF / skin / walk / directional shadow: [samples/gltf-walk-project](../../samples/gltf-walk-project/luxury.project.json)

Проверка структуры манифеста, сцены и путей без GPU и без запуска игрового кода:

```powershell
./target/debug/luxury-player.exe --validate-project C:\path\to\my-game
```

Подробная схема полей (`schema_version` `1..=11`), лимиты (64 KiB manifest, 8 MiB scene, 16 MiB source asset) и ограничения описаны в [PROJECT_FORMAT](../dev/PROJECT_FORMAT.md).

## 2. Редактирование через `luxury-editor`, `Cook Cache` и MCP

### Нативный редактор и headless-проверка (`luxury-editor`)
Редактор (`apps/editor`) работает исключительно через движковый `CommandGateway` (атомарный batch, optimistic revision, undo/redo, lock владельца проекта, блокировка записей в режиме `Play`):

```powershell
cargo run --offline --locked -p luxury-editor -- --headless-check --project C:\path\to\my-game
cargo run --offline --locked -p luxury-editor -- --project C:\path\to\my-game --backend auto
```

Поддерживаемые возможности (`apps/editor`):
- 3D Bodies/Light Inspector (`name`, `center`, `half_extents`, `dynamic` с защитой от снятия флага у `character`), **3D Viewport Picking + X/Y/Z Axis Gizmos**, кнопка `Cook Cache`;
- 2D Hierarchy (`+ New Entity`, `Delete`, имя, `translation`);
- `Play` / `Stop` (3D `PlaySession3D` с анимацией и тенями), `Undo` (`Ctrl+Z`), `Redo` (`Ctrl+Y`/`Ctrl+Shift+Z`), `Save` (`Ctrl+S`), масштабирование интерфейса `Zoom -` / `Zoom +` (`0.75..=2.0`).

### Офлайн-приготовление бинарного кэша (`.luxury/cache`)
```powershell
./target/release/luxury-player.exe --cook-cache --project C:\path\to\my-game
```

### Подключение AI-инструментов по MCP (`--mcp-stdio`)
Read-only MCP-сервер в standalone player (`2025-11-25`, 11 read-only tools) и host-granted write-MCP в редакторе (опционально через `--mcp-allow-write` / `--mcp-allow-delete` / `--mcp-allow-save` на одном `CommandGateway`):

```powershell
./target/debug/luxury-player.exe --mcp-stdio --project C:\path\to\my-game
./target/debug/luxury-editor.exe --project C:\path\to\my-game --mcp-stdio --mcp-allow-write --mcp-allow-save
```

Во время работы `--mcp-stdio` или открытого `ProjectOwner` в корне проекта удерживается `.luxury-owner.lock`, не позволяющий второму владельцу перезаписать сцену (`PROJECT_BUSY`).

## 3. Standalone-запуск и симуляция

### Интерактивный запуск с экранами `Title` / `Pause` / `Settings`
Для работы рядом с `luxury-player.exe` должен лежать каталог `assets/clear-color.txt` (его копируют `tools/build.ps1` и `tools/package-player.ps1`):

```powershell
./target/debug/luxury-player.exe --project C:\path\to\my-game --backend auto
```

Управление по умолчанию (полностью с клавиатуры, мышь не требуется):
- На экране `LUXURY ENGINE` (`Title`): `Up`/`Down`/`Tab`/`Home`/`End` — выбор пункта, `Enter`/`Space` — `PLAY` / `SETTINGS` / `QUIT`.
- В игре: `WASD` / стрелки (движение), `Shift` (sprint), `Space` (прыжок в 3D), `P` (пауза), `R` (рестарт), `M` (mute), `Escape` (открыть/закрыть `Pause` или вернуться из `Settings`).
- В `Settings`: настройка `MUTED`, `VOLUME` (`0..100%`), `TEXT SCALE` (`0.75..=2.00`), `REDUCED MOTION` (snap 3D follow-камеры без easing-дрейфа), переназначение всех 9 клавиш с защитой от дубликатов и `RESET CONTROLS`.
- Настройки сохраняются **вне папки проекта** (`%APPDATA%\LuxuryEngine\player.settings.json`, `~/.config/luxury-player/settings.json` или `LUXURY_PLAYER_SETTINGS`), чтобы не смешивать предпочтения игрока с авторской сценой.

### Автоматические headless-проверки перед сборкой пакета

```powershell
./target/debug/luxury-player.exe --simulate-game --project ./samples/collect-project
./target/debug/luxury-player.exe --simulate-game3d --project ./samples/gltf-walk-project
./target/debug/luxury-player.exe --project ./samples/collect-project --smoke --backend dx12 --no-audio
```

## 4. Сборка dev-пакета и восстановление при сбое

Создание автономного ZIP-пакета и его проверка вне checkout:

```powershell
$pkg = ./tools/package-player.ps1 -IncludeSymbols -IncludeCollect
./tools/test-package.ps1 -PackageDirectory $pkg.PackageDirectory
```

Подробности по кэшу `target/` (пороги 8 GiB warning / 12 GiB stop) и командам сборки — в [BUILD](BUILD.md). При обрыве записи сцены предыдущая рабочая копия сохраняется в `<startup_scene>.bak` и восстанавливается явно через `ProjectOwner::recover_backup` только после валидации манифестом (см. [QUALITY](../project/QUALITY.md#сохранность-проекта-и-assets)).
