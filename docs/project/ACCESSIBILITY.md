# Accessibility — матрица проверенного и границ (M5)

> Это **матрица ограничений**, а не заявление «доступно». Каждая строка опирается на конкретный тест или явно помечена `не реализовано` / `не проверено`. Термины — [QUALITY](./QUALITY.md#что-означает-готово): `verified` — только если указан тест. Срезы — в [STATUS](./STATUS.md). Обновлено: 2026-11-29. Экранный reader, визуальный DPI на живом экране и реальное audio-устройство **не проверялись**.

## Управление

| Действие | Клавиатура | Gamepad | Focus / альтернатива | Состояние |
| --- | --- | --- | --- | --- |
| Движение (2D и 3D) | Переназначаемые биндинги (`WASD` по умолчанию) + вторичные стрелки (`action_for_key_with`) | **не реализовано** (`gilrs` отсутствует в offline registry; ADR-кандидат не принят) | мышь не требуется; фокус-лосс сбрасывает зажатые действия | **verified CPU**: `movement.rs` (`custom_bindings_remap_movement_jump_and_controls`, `sprint_is_bound_and_focus_loss_releases_all_held_actions`), `--simulate-game`/`--simulate-game3d` |
| Sprint | Переназначаемый биндинг (`Shift` по умолчанию) | не реализовано | сбрасывается при `Focused(false)` | **verified CPU**: `sprint_is_bound_and_focus_loss_releases_all_held_actions` |
| Pause / Restart / Mute | Переназначаемые (`P`/`R`/`M` по умолчанию; `Escape` открывает/закрывает Pause) | не реализовано | все действия доступны и из Pause/Settings меню | **verified CPU**: `control_for_key_with`, `pause_and_settings_navigation_adjust_and_rebind` |
| Меню (`Title`, `Pause`, `Settings`) | Интерактивный старт открывает `Title` (`PLAY`/`SETTINGS`/`QUIT`); `Escape` → `Pause` (`RESUME`/`RESTART`/`SETTINGS`/`TITLE`/`QUIT`) → `Settings` (`Muted`/`Volume`/`Text Scale`/`Reduced Motion`/9 биндингов/`Reset Controls`/`Back`); фокус `Up`/`Down`/`Tab`/`Home`/`End`, изменение `Left`/`Right`/`Enter`, отмена capture по `Escape` и `Focused(false)` | не реализовано | явный focus order, видимая жёлтая рамка фокуса (`FOCUS_BORDER`) + `>` маркер | **verified CPU + GPU (offscreen)**: `menu.rs`, `hud.rs`, `hud_scaling_gpu.rs` (RTX 3060 DX12 + Vulkan) |
| Редактор (`egui-spike`) | `Zoom -`/`Zoom +` (`0.75..=2.0` через `ctx.set_zoom_factor`), `Ctrl+Z`/`Ctrl+Y`/`Ctrl+S`, `Enter` commit | — | read-only блокировка во время `Play` | **verified headless**: `luxury-egui-spike` `keyboard_shortcuts_and_zoom_scale_drive_gateway_and_egui` |

## Визуальное и слуховое

| Требование | Что есть | Состояние |
| --- | --- | --- |
| Масштаб текста | `text_scale` 0.75…2.0 → множитель DPI-масштаба HUD `((h/270)·s).clamp(1,5).round()`; floor 1 = минимально читаемый 7 px глиф, потолок 5 не выталкивает текст за окно; NaN/∞/≤0 → 1.0. Целочисленный scale: на кадре 288 px 0.75 и 1.0 совпадают, на 720 px различимы все три значения. **Дефект (раунд 43):** прежний floor 2.0 полностью съедал настройку на кадрах < 720 px — найден GPU-тестом | **verified CPU**: `hud.rs` `text_scale_enlarges_hud_but_never_leaves_the_window`, `text_scale_takes_effect_on_small_frames`; **verified GPU без окна**: `hud_scaling_gpu.rs` — 14/14/27 px на 512×288, 27/41/68 px на 1280×720, DX12 + Vulkan |
| Читаемость в DPI | Логика масштаба проверена; высотный DPI-член `h/270` проверен на пикселях (тот же scale даёт 14 px на 288p и 41 px на 720p); **визуальная** читаемость при Windows 100/150/200 % | **не проверено** (требует GPU-экрана) |
| Альтернативы звуковым сигналам | Win/lose/pause/goal дублируются HUD-текстом на экране (`OverlayScene`) | **verified CPU**: HUD snapshot/overlay tests (M3-08…M3-10) |
| Volume | `volume` 0…1 → kira master track (dB, `0 → SILENCE`); authored-баланс кью сохранён | **verified CPU**: `settings.rs`; **слухом не проверено** (нет audio-устройства в проверке) |
| Reduced motion | Поле `reduced_motion` хранится/валидируется/редактируется в `Settings` и подключено к 3D follow-камере (`PlaySession3D` + `FollowCamera3D`: snap без easing-дрейфа при `true`, живое переключение через `set_reduced_motion`) | **verified CPU**: `play3d::tests::follow_camera_respects_reduced_motion_and_resets_on_restart`, `camera3d::tests::follow_camera_with_reduced_motion_snaps_to_the_target` |
| Контраст/палитра | Bitmap HUD 5x7, authored-цвета; WCAG-контраст не измерялся | **не проверено** |

## Что это означает для exit gate M5

Exit gate требует: «2D-пример проходится с клавиатуры, настройки сохраняются, UI читаем в проверенных DPI, публикуется матрица accessibility». Состояние:

- клавиатурный проход и переназначение — **verified CPU** (`movement.rs`, `menu.rs`, `settings.rs`);
- сохранение настроек (включая `bindings`) — **verified CPU** (round-trip, обратная совместимость без `bindings`, bounded 64 KiB, конфликт биндингов отклоняется);
- меню паузы/настроек, видимый фокус и масштабирование HUD на пикселях — **verified GPU (offscreen DX12 + Vulkan)** (`hud_scaling_gpu.rs` на RTX 3060);
- **остаётся открытым**: визуальная проверка DPI/контраста и клавиатуры на живом нативном окне (Windows + Linux), screen reader; gamepad отложен по [ADR-021](../architecture/ADR.md#adr-021--отложить-gamepad-gilrs-в-10-keyboard-only--remapping-как-baseline-accepted-2026-11-29).

Gate M5 остаётся **открытым** до закрытия нативной интерактивной приёмки, screen-reader/ограничений и решения по gamepad/title screen.
