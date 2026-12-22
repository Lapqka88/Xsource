# Дорожная карта: Half-Life 2 (Глава 1) + RTX и DLSS на Xsource

Этот документ фиксирует поэтапный план достижения совместимости для запуска **Half-Life 2: Глава 1 («Прибытие» / Point Insertion, `d1_trainstation_01..06`)** на самостоятельном Rust-движке **Xsource** (без закрытого кода, DLL и скриптов Valve) с одновременным добавлением современного рендера (RTX Ray Tracing, темпоральный апскейлинг TAAU, архитектура NVIDIA DLSS).

> [!IMPORTANT]
> Совместимость оценивается отдельно для каждого формата и подсистемы. Для проверки HL2 используются только локальные файлы владельца; игровые ассеты в репозиторий не добавляются.

## Текущий статус (Этапы 1–5 выполнены)

| Подсистема | Статус | Детали |
| --- | --- | --- |
| Импорт карт BSP/VMF | Готово | VBSP 19–21, VMF, displacement-рельеф, HDR lightmaps, сохранение pivot для `func_door_rotating`/`func_tracktrain`/`func_rotating` |
| Ресурсы Source 1 | Готово | `gameinfo.txt` (`SearchPaths`), `*_dir.vpk` (включая `*_sound*`), `.gma`, `custom/`, `addons/`, VMT/VTF, MDL/VVD/VTX (статические и скелетные), `.phy`, `.vcd`, `soundscript`, `.wav`/`.mp3`, `closecaption_*.txt` |
| Формат сцен | Готово | `XSC2` с обратной совместимостью чтения `XSC1` |
| Проекты и перекомпиляция | Готово | `xproject.json` v1, конвертация модов в `.xscene`, экспорт автономного билда |
| Рантайм и редактор | Готово | **Xsource Studio** (`eframe`/`egui`), Undo/Redo, 3D-гизмо, `xsource-player`, `trigger_changelevel`, субтитры, `winmm`-аудио |
| Рендер RTX + TAAU / DLSS | Готово | `wgpu 30` `EXPERIMENTAL_RAY_QUERY` (BLAS/TLAS с динамическим обновлением скелетных мешей, тени, отражения, RTGI, RTX Релайт), Motion Vectors + Halton Jitter + YCoCg TAAU/RCAS, честная детекция NVIDIA/Streamline |
| Физика игрока и пропов | Базовая | AABB-vs-triangle (SAT), ходьба, бег, прыжок, присед, ступеньки, `noclip`, `prop_physics` (гравитация, отскок, подбор `E` и бросок `ЛКМ`) |
| Entity I/O VM и динамика | Готово | Очередь событий (`\x1b`/`,`), `!player`/`!self`/`!activator`/wildcard `*`, `logic_*`, `math_counter`, `func_tracktrain`+`path_track`, `func_door_rotating`, `func_button`, `func_brush`, `func_breakable`, `point_viewcontrol`, `env_fade`, `env_shake`, `point_teleport`, `game_text`/`env_message`, триггеры |
| Анимация, `.vcd` и аудио | Готово | Скелетный скиннинг MDL (`Bone`/`AnimationClip`/`SequenceInfo`, кросс-фейд, 1D pose parameters), `.vcd` + `logic_choreographed_scene` + `scripted_sequence`, WAV (PCM 8/16/24/32, float32, IMA ADPCM), MP3-заголовки (длительность), `soundscript`, `closecaption`, 3D-микшер |

## Этап 3 (выполнен): RTX Ray Tracing + TAAU / DLSS

- **Аппаратная трассировка лучей (`wgpu 30`, Vulkan/DX12, `EXPERIMENTAL_RAY_QUERY`)**:
  - Автоматический запрос RT-фичи и лимитов BLAS/TLAS при наличии поддержки на GPU (например, NVIDIA GeForce RTX 3080).
  - Выровненный 48-байтный буфер вершин + буферы индексов и метаданных инстансов (`RtInstanceMeta`).
  - Построение BLAS на меш и динамическое обновление TLAS при перемещении дверей, пропов и объектов.
  - **RTX Тени**: мягкая полутень от солнца (с угловым разбросом и темпоральной ротацией) + теневые лучи к ближайшим точечным источникам.
  - **RTX Отражения**: физически корректные отражённые лучи с барицентрической выборкой материала и освещения в точке попадания.
  - **RTX GI**: косинусно-взвешенные лучи непрямого освещения (цветовой отскок + RTAO).
  - **RTX Релайт Source-карт**: отключение запечённых lightmap для полного динамического переосвещения сцены.
  - Гарантированный fallback на классический растеризационный пайплайн для адаптеров без RT.
- **Motion Vectors + Halton Jitter + Темпоральный апскейлинг (TAAU)**:
  - Генерация векторов движения в `Rg16Float` для камеры и движущихся объектов (`prev_model`).
  - 16-кадровая последовательность Halton(2, 3) в проекции.
  - YCoCg neighborhood/variance clipping (подавление гостинга и RT-шума), выбор ближайшей глубины в 3×3 окне, RCAS-шарпенинг, ACES Filmic.
  - Пресеты: `Выкл (FXAA)`, `TAAU Нативный (100%)`, `Качество (67%)`, `Баланс (58%)`, `Производительность (50%)`, `Ультра (33%)`.
- **Интеграция NVIDIA DLSS**:
  - Архитектура готова (джиттер, векторы движения, глубина, внутреннее/выходное разрешение).
  - Модуль `dlss.rs` честно проверяет наличие GPU NVIDIA и проприетарных библиотек `sl.interposer.dll` / `nvngx_dlss.dll` (Streamline SDK).
  - По умолчанию работает кроссплатформенный WGSL-апскейлер **TAAU**; подключение нативного DLSS потребует отдельного опционального backend-адаптера с установленным локально NVIDIA Streamline SDK.

## Этап 4 (выполнен): Source 1 Entity I/O VM и динамика мира

Реализовано в `crates/engine/src/io.rs` и `crates/engine/src/sim.rs`, вывод эффектов/подсказок подключён в **Xsource Studio** и `xsource-player`:

- **Entity I/O очередь событий**: разбор выходов (`Output -> target,Input,param,delay,refire`), очередь отложенных событий по времени симуляции, `targetname` и wildcard `*`.
- **Логические сущности**: `logic_auto`, `logic_relay`, `logic_timer`, `logic_case`, `logic_branch`, `math_counter`, `trigger_once`, `trigger_multiple`, `trigger_look`, `trigger_hurt`, `trigger_push`.
- **Подвижная геометрия и интерактив**: `func_tracktrain` + `path_track` (поезд в начале `d1_trainstation_01`), `func_door_rotating`, `func_button`, `func_brush` (`Enable`/`Disable`), `func_breakable`, `env_spark`.
- **Камеры, экранные эффекты и телепортация**: `point_viewcontrol` (камеры катсцен), `env_fade`, `env_shake`, `point_teleport`, `game_text`, `env_message`.
- **Физика пропов**: парсинг `.phy` (`vformats::phy`), динамические тела `prop_physics` (банки, ящики, чемоданы), подбор и бросок предметов (`E`).

## Этап 5 (выполнен): Скелетная анимация MDL, катсцены `.vcd` и звук

Реализовано в `crates/engine/src/{anim,choreo,audio}.rs`, `crates/engine/src/sim.rs`, `crates/renderer/src/geometry.rs` (динамический upload вершин + BLAS update) и `crates/studio/src/audio_out.rs` (`winmm` двойной буфер на Windows, no-op на других ОС). Формат сцен обновлён до `XSC2` с обратной совместимостью `XSC1`. Декодирование PCM для MP3 не включено (только метаданные длительности/частоты) во избежание сторонних зависимостей.

## Этап 6 (текущий): NPC, навигация и прохождение `d1_trainstation_01..06`

- **Базовый ИИ и маршруты**: граф навигации (`info_node`, `path_corner`), состояния `idle / walk_to / look_at / play_sequence / follow`, базовое поведение граждан, метрокопов, G-Man, Барни, Аликс и Кляйнера.
- **Ключевые сцены Главы 1**:
  1. `d1_trainstation_01`: речь G-Man (`point_viewcontrol` + `.vcd`), поезд (`func_tracktrain`), вокзал и диалоги на перроне.
  2. `d1_trainstation_02`: выход на площадь с цитаделью, метрокоп и банка, интерактивный проход.
  3. `d1_trainstation_03`: квартиры, облава метрокопов, бегство по этажам.
  4. `d1_trainstation_04`: крыши, встреча с Аликс, лифт к лаборатории.
  5. `d1_trainstation_05`: лаборатория Кляйнера, костюм HEV (`item_suit`), сбой телепорта (`env_fade`, `point_teleport`).
  6. `d1_trainstation_06`: переулок, переход в Главу 2.
- **Критерий завершения**: локальный пользователь проходит `d1_trainstation_01..06` от начала до конца в `xsource-player` с включёнными RTX и TAAU, без падений и без закрытого кода Valve.
