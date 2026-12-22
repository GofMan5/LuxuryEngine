# Third-Party Licenses & Notices Inventory (M8)

> Источник фактов: `cargo metadata --offline --locked --filter-platform x86_64-pc-windows-msvc --format-version 1` по [Cargo.lock](../../Cargo.lock) (проверено 2026-12-07). Это технический inventory лицензий закэшированного графа; **первосторонняя лицензия самого LuxuryEngine и юридическая приёмка перед публикацией владельцем не утверждались** (`publish = false`, см. [README](../../README.md#license)).

## Сводка по закрытиям (Windows `x86_64-pc-windows-msvc`)

| Срез | Внешних crate'ов | Без поля `license` | GPL-only / AGPL-only | Примечательные лицензии |
|---|---|---|---|---|
| Весь workspace (normal+build+dev) | **206** | 0 | 0 | `triple_buffer` (`MPL-2.0`), `epaint_default_fonts` (`OFL-1.1 AND Ubuntu-font-1.0`), `self_cell` (`Apache-2.0 OR GPL-2.0-only`), `unicode-ident` (`Unicode-3.0`), `hexf-parse` (`CC0-1.0`), `jiff` (`Unlicense OR MIT`) |
| `luxury-player` (normal+build) | **173** | 0 | 0 | `triple_buffer 9.0.1` (`MPL-2.0`), `unicode-ident 1.0.27`, `hexf-parse 0.2.1`; **без** `epaint_default_fonts` |
| `luxury-editor` (normal+build) | **196** | 0 | 0 | `egui-wgpu`/`egui-winit 0.35.0` (`MIT OR Apache-2.0`), `epaint_default_fonts 0.35.0` (`(MIT OR Apache-2.0) AND OFL-1.1 AND Ubuntu-font-1.0`), `self_cell 1.3.0` (`Apache-2.0 OR GPL-2.0-only`, выбирается `Apache-2.0`) |
| `luxury-core` | **0** | — | — | Только Rust `std` |

## Прямые внешние зависимости workspace (20 крейтов, офлайн `cargo metadata`)

Проверено 2026-12-22 через `cargo metadata --offline --locked --filter-platform x86_64-pc-windows-msvc --format-version 1` по [Cargo.lock](../../Cargo.lock) (`0` git / не-`crates.io` источников, `0` отсутствующих полей `license`; после Dependabot PR #6: `hecs 0.11.2 → 0.11.4`, `rmcp 3.11.0 → 3.16.0` (убрал `chrono 0.4.45` / `RUSTSEC-2026-0543`, заменён на `jiff 1.1.1`), `sha2 0.11.1 → 0.11.3`, `tokio 1.54.1 → 1.54.2`, `uuid 1.23.1 → 1.29.3`).

| Крейт | Версия | SPDX-лицензия |
|---|---|---|
| `cap-fs-ext` | `4.0.3` | `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` |
| `cap-std` | `4.0.3` | `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` |
| `egui` | `0.35.0` | `MIT OR Apache-2.0` |
| `egui-wgpu` | `0.35.0` | `MIT OR Apache-2.0` |
| `egui-winit` | `0.35.0` | `MIT OR Apache-2.0` |
| `epaint_default_fonts` | `0.35.0` | `(MIT OR Apache-2.0) AND OFL-1.1 AND Ubuntu-font-1.0` |
| `glam` | `0.30.10` | `MIT OR Apache-2.0` |
| `hecs` | `0.11.4` | `MIT OR Apache-2.0` |
| `image` | `0.25.10` | `MIT OR Apache-2.0` |
| `kira` | `0.12.6` | `MIT OR Apache-2.0` |
| `pollster` | `0.4.0` | `Apache-2.0/MIT` |
| `rmcp` | `3.16.0` | `Apache-2.0` |
| `serde` | `1.0.230` | `MIT OR Apache-2.0` |
| `serde_json` | `1.0.157` | `MIT OR Apache-2.0` |
| `sha2` | `0.11.3` | `MIT OR Apache-2.0` |
| `skrifa` | `0.42.1` | `MIT OR Apache-2.0` |
| `tokio` | `1.54.2` | `MIT` |
| `uuid` | `1.29.3` | `Apache-2.0 OR MIT` |
| `wgpu` | `29.0.4` | `MIT OR Apache-2.0` |
| `winit` | `0.30.13` | `Apache-2.0` |

## Пакеты, требующие отдельного notice при дистрибуции

1. **`triple_buffer 9.0.1`** (`MPL-2.0`, транзитивно через `kira 0.12.6` в `luxury-player`): слабый file-level copyleft. При распространении бинарного `luxury-player` следует сохранять уведомление о доступности исходников модификаций этого файла.
2. **`epaint_default_fonts 0.35.0`** (`(MIT OR Apache-2.0) AND OFL-1.1 AND Ubuntu-font-1.0`, только `luxury-editor`): встроенные шрифты `Ubuntu` и `Hack` (при сохранении в production editor потребуется вложить тексты `OFL-1.1` и `Ubuntu Font Licence 1.0` в дистрибутив).
3. **`self_cell 1.3.0`** (`Apache-2.0 OR GPL-2.0-only`, в `luxury-editor`): двойная дизъюнктивная лицензия; проект использует вариант `Apache-2.0`.
4. **`unicode-ident 1.0.27`** (`(MIT OR Apache-2.0) AND Unicode-3.0`): требует сохранения уведомления Unicode-3.0 при копировании таблиц/кода.
5. **`hexf-parse 0.2.1`** (`CC0-1.0`), `Zlib` (`foldhash`/`zlib`-подобные), `ISC` (`libloading` / др.), `BSD-2-Clause` / `BSD-3-Clause` / `0BSD`: пермиссивные лицензии; стандартные copyright notices включаются в итоговый `THIRD-PARTY-NOTICES.txt` при релизе M8.

## Проектные ассеты и samples

- [assets/clear-color.txt](../../assets/clear-color.txt), [samples/sprite-project](../../samples/sprite-project/luxury.project.json), [samples/collect-project](../../samples/collect-project/luxury.project.json), [samples/cube3d-project](../../samples/cube3d-project/luxury.project.json), [samples/gltf-triangle-project](../../samples/gltf-triangle-project/luxury.project.json), [samples/gltf-walk-project](../../samples/gltf-walk-project/luxury.project.json), [samples/polygon3d-project](../../samples/polygon3d-project/luxury.project.json) созданы внутри репозитория без заимствованных сторонних ассетов.

## Непокрытые границы (до M8 release gate)

- **Linux-специфичное закрытие (`x86_64-unknown-linux-gnu`)**: в локальном offline-кэше Windows отсутствует `alsa v0.11.0`, поэтому Linux `cargo metadata` и проверка системных shared-библиотек (`libvulkan`, `libasound`, `libx11`/`wayland`) должны выполняться отдельно на Linux-стенде.
- **Advisory / CVE scan**: `cargo-audit` / `cargo-deny` не установлены в offline-среде и не запускались; см. также известное ограничение TLS revocation при прежнем Windows fetch в [DEPENDENCIES](DEPENDENCIES.md#capability-filesystem-dependency-добавлена-m2-04-2026-11-21).
- **Упаковка `NOTICES` в архив**: [package-player.ps1](../../tools/package-player.ps1) пока выпускает dev-пакет без LICENSE-гранта (`DEV ONLY. NO LICENSE GRANT`); включение финального `THIRD-PARTY-NOTICES.txt` и лицензии репозитория выполняется после утверждения прав владельцем.
