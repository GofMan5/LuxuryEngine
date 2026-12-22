# Quiet Bay Beacon («Маяк Тихого Залива»)

Компактная атмосферная low-poly 3D-игра-загадка (5–10 минут) на **LuxuryEngine** (`Schema 11`), сгенерированная полностью изолированно в `games/quiet-bay-beacon/` с 3D-ассетами из **Sculta** (`--strict`, `WT=ok NM=0`).

## Сюжет и 3 связанных квеста

1. **QUEST 1/3: LAST LOG** — высадившись на причале у гавани в сумерках, дойти до будки смотрителя и прочитать журнал на радиостоле (`[E]`).
2. **QUEST 2/3: THREE FIRES** — активировать **3 энергоячейки** у ориентиров острова (в **любом** порядке; повторные нажатия не ломают счётчик):
   - лодочный сарай (`boathouse`),
   - каменная арка (`stone_arch`),
   - старая вышка (`watchtower`).
3. **QUEST 3/3: STORM SIGNAL** — подняться к башне маяка и запустить пульт (`[E]`). До сбора `3/3` ячеек пульт заблокирован с понятной подсказкой. После активации:
   - включается вращающийся двойной луч маяка (`beacon_beam`) и мощный поворотный `Spot`-прожектор,
   - атмосфера переключается с холодных сумерек на тёплый рассветный горизонт,
   - отображается финал истории и победный экран с чистым рестартом (`R`).

## Управление

- `WASD` / стрелки — движение (относительно камеры)
- `Shift` — спринт
- `Space` — прыжок
- `E` — взаимодействие с радиостолом, энергоячейками и пультом маяка
- `LMB` / `RMB` + мышь — вращение камеры, колёсико — зум
- `R` — полный рестарт (квесты, диалоги, свет, атмосфера, позиция)
- `M` — звук вкл/выкл, `Esc` / `P` — меню паузы
- `F1` — оверлей профайлера, `F3` — границы коллайдеров, `F6` — цикл день/ночь

## Ассеты и аудио

- **16 Sculta `.sculta` -> `.glb` -> `.gltf` + `.bin`** (чистые относительные POSIX URI без `\`, `..`, пробелов, `check_relative_uri`-совместимые; 4-view `.png` превью лежат в `previews/`).
- **2 процедурных `.wav` (PCM mono 22050 Hz)**: `ocean_wind.wav` (прибой и ветер), `beacon_hum.wav` (гул маяка/радио).
- Перегенерация:
  ```powershell
  python games/quiet-bay-beacon/tools/build_assets.py
  python games/quiet-bay-beacon/tools/build_scene.py
  ```

## Запуск и проверка

```powershell
# Валидация (Schema 11, все 18 ассетов)
.\target\release\luxury-player.exe --validate-project games\quiet-bay-beacon

# Прогрев бинарного кэша LUXCOOK1
.\target\release\luxury-player.exe --cook-cache --project games\quiet-bay-beacon

# Автоматический сквозной тест сюжета (lock -> log -> 3 ячейки -> dup guard -> won -> restart)
.\target\release\luxury-player.exe --simulate-story --project games\quiet-bay-beacon

# Живой запуск игры
.\target\release\luxury-player.exe --project games\quiet-bay-beacon --backend vulkan --quality cinematic
```

## Измеренная производительность (`--release`, RTX 3060, `1280×720`, `Vulkan Immediate`, `4× MSAA`)

| Пресет | FPS avg | 1% low | Wall avg / p50 / p95 / p99 | GPU frame | Draw / Indirect |
|---|---:|---:|---:|---:|---:|
| `cinematic` | `520.3` | `179.9` | `1.922 / 1.460 / 3.686 / 3.980 ms` | `0.846 ms` | `4 / 82` |
| `ultra` | `434.2` | `212.3` | `2.303 / 1.780 / 4.352 / 4.584 ms` | `0.882 ms` | `4 / 82` |
