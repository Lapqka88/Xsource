# Xsource

Самостоятельный 3D-движок и графический редактор уровней на Rust с импортом игр и модов Source 1, системой проектов и сборкой автономных игр (`xsource-player`). Рендер построен на `wgpu`, интерфейс редактора — на `eframe`/`egui`.

## Запуск

Открыть графический редактор **Xsource Studio** с демонстрационной сценой «Док 07»:

```sh
cargo run --release --locked --bin xsource
```

Открыть проект (`xproject.json` или каталог), карту, модель, текстуру или сцену `.xscene`:

```sh
cargo run --release --locked --bin xsource -- examples/test_chamber.vmf
cargo run --release --locked --bin xsource -- path/to/map.bsp --mount path/to/game_dir
cargo run --release --locked --bin xsource -- path/to/project_dir
```

Запустить автономный игровой рантайм **Xsource Player** (без редактора):

```sh
cargo run --release --locked --bin xsource-player -- path/to/project_or_dist
```

Если аргумент не указан, `xsource-player` ищет `xproject.json` рядом с исполняемым файлом, затем в текущей директории; иначе запускает встроенную сцену «Док 07».

Для загрузки текстур и моделей укажите `--mount` с каталогом установленной игры (содержащим `gameinfo.txt`, `*_dir.vpk`, `.gma`, `custom/` или `addons/`) либо подключите его прямо в нижней панели редактора. Для BSP внутри `maps/` корень игры определяется автоматически.

## Проверка и режимы командной строки

```sh
cargo run --release --locked -p xsource --example inspect -- examples/test_chamber.vmf
cargo run --release --locked --bin xsource -- --render out.png --bench 60
cargo run --release --locked --bin xsource -- --rtx --upscale quality --render rtx.png --bench 60
cargo run --release --locked --bin xsource -- --ui-capture ui.png
cargo run --release --locked --bin xsource-player -- --ui-capture player.png
cargo test --workspace --release --locked
```

Флаги `xsource`: `--mount GAME_DIR`, `--play`, `--size WIDTHxHEIGHT`, `--render FILE.png`, `--ui-capture FILE.png`, `--bench FRAMES`, `--camera X Y Z YAW PITCH`, `--rtx`, `--rtx-relight`, `--upscale off|native|quality|balanced|performance|ultra`, `--no-shadows`, `--no-ao`, `--no-aa`, `--exposure VALUE`.
Флаги `xsource-player`: `[PROJECT_OR_SCENE]`, `--level ID`, `--size WxH`, `--ui-capture FILE.png`.

## Возможности Xsource Studio

- **Рендер (`wgpu 30`)**:
  - Forward HDR (`Rgba16Float`), Motion Vectors (`Rg16Float`), ACES Filmic, sRGB, текстурный атлас с мип-уровнями, HDR lightmap из BSP, тени солнца (`2048²`), SSAO, FXAA, режимы просмотра буферов (освещение, альбедо, нормали, свет).
  - **RTX Ray Tracing (`EXPERIMENTAL_RAY_QUERY`, BLAS/TLAS)**: мягкие RT-тени от солнца и ближайших точечных источников, RT-отражения, RTGI (непрямое освещение и RTAO), режим **RTX Релайт** для динамического переосвещения Source-карт без lightmap. При отсутствии поддержки RT на GPU автоматически используется растеризация.
  - **Темпоральный апскейлинг (TAAU) и статус NVIDIA DLSS**: Halton(2, 3) джиттер, YCoCg variance clipping, dilation векторов движения по глубине, RCAS-шарпенинг; пресеты `FXAA / TAAU 100% / 67% / 58% / 50% / 33%`. Модуль `dlss.rs` проверяет GPU NVIDIA и локальные DLL Streamline/NGX; нативный DLSS требует отдельного опционального адаптера с установленным NVIDIA Streamline SDK.
- **Проекты и разбор Source 1 (`xproject.json`)**:
  - Создание нового проекта из шаблонов (**Док 07**, **Тестовая камера**, **Пустой уровень**).
  - Мастер **Импорт игры / мода Source 1**: разбор `gameinfo.txt` (`SearchPaths`, `|gameinfo_path|`, `|all_source_engine_paths|`, `/*`), `*_dir.vpk`, `.gma` (Garry's Mod Addons), `custom/` и `addons/`, выбор карт и перекомпиляция уровней в `.xscene` с обнаружением переходов `trigger_changelevel`.
  - **Сборка автономной игры**: упаковка уровней, настроек игры и копирование рантайма `xsource-player` в выходной каталог (без утечки абсолютных путей исходного компьютера в `xproject.json`).
- **Редактор уровней**:
  - Иерархия сцены с поиском, фильтром по типу, переключением видимости, созданием примитивов и сущностей.
  - 3D-вьюпорт с камерой полёта (`ПКМ` + `WASD`/`Q`/`E`/`Shift`), панорамированием (`СКМ` или `Alt+ЛКМ`), выбором кликом (`ЛКМ`), компасом осей Hammer (`+X`/`+Y`/`+Z`), маркерами сущностей и 3D-гизмо (`Q` — выбор, `W` — перемещение, `E` — вращение, `R` — масштаб) с привязкой к сетке и углам.
  - Инспектор с вкладками **Объект** (трансформ, оттенок, материал, параметры света/дверей, `KeyValues`), **Материалы** (редактирование и создание материалов в реальном времени) и **Сцена** (солнце, дымка, FOV, экспозиция, сводка GPU).
  - История **Undo/Redo** (`Ctrl+Z` / `Ctrl+Y`), дублирование (`Ctrl+D`), удаление (`Del`), фокус (`F`), сохранение и открытие `.xscene` (`Ctrl+S`).
  - Нижняя панель: **Проект**, **Контент Source / VPK** (монтирование, фильтр, открытие ресурсов и вставка `.mdl` в текущую сцену) и **Консоль**.
- **Режим игры (`F5` / `Esc`) и `xsource-player`**:
  - Контроллер от первого лица (`WASD`, `Пробел` — прыжок, `Shift` — бег, `Ctrl` — присед, `E` — действие/подбор, `ЛКМ` — бросок пропа, `V` — свободный полёт `noclip`), AABB-коллизия по треугольникам, подъём по ступенькам, `trigger_changelevel`.
  - **Source 1 Entity I/O VM**: очередь отложенных событий (`\x1b` и `,`), `!player`/`!self`/`!activator`/wildcard `*`, `logic_auto`, `logic_relay`, `logic_timer`, `logic_branch`, `logic_case`, `math_counter`.
  - **Динамика мира, эффекты и физика пропов**: `func_door`, `func_movelinear`, `func_door_rotating` (с сохранением pivot), `func_button`, `func_tracktrain` + `path_track` (с переносом игрока, пропов и `parentname`-объектов), `func_brush`, `func_breakable`, `point_viewcontrol`, `env_fade`, `env_shake`, `point_teleport`, `game_text`/`env_message`, триггеры (`once`, `multiple`, `teleport`, `push`, `hurt`, `look`), `env_spark`, динамические `prop_physics` (чтение массы и `surfaceprop` из `.phy`).
  - **Анимация MDL, катсцены `.vcd` и аудио**: скелетный скиннинг с кросс-фейдом и 1D pose parameters (автосинхронизация вершин и BLAS под RTX), `logic_choreographed_scene`, `scripted_sequence`, `ambient_generic`, `env_soundscape`, WAV-декодер (PCM 8/16/24/32, float32, IMA ADPCM), `soundscript`, субтитры `closecaption`, 3D-микшер и вывод через `winmm` на Windows.
  - Формат сцен: `XSC2` (с обратной совместимостью чтения `XSC1`).

## Текущие ограничения

- Импорт карт и модов Source 1 не запускает оригинальные DLL, скрипты, NPC или сетевой код.
- Поддерживаются MDL/VVD/VTX (статические и скелетные с CPU-скиннингом и синхронизацией BLAS), VMT/VTF, VMF и VBSP 19–21 (GoldSrc BSP 30 не поддерживается). Для MP3 читаются только заголовки (длительность/частота) без PCM-декодирования; вывод звука реализован через `winmm` на Windows.
- Дорожная карта полной совместимости **Half-Life 2: Глава 1** (выполнены Этапы 1–5; далее ИИ NPC и прохождение `d1_trainstation_01..06`) зафиксирована в [docs/roadmap_hl2_rtx.md](docs/roadmap_hl2_rtx.md).
- Нативный NVIDIA DLSS (Streamline SDK) пока не подключён — активен кроссплатформенный темпоральный апскейлер WGSL TAAU.
- Масштаб и оси совпадают с Hammer: `+X` вперёд, `+Y` влево, `+Z` вверх; углы `pitch, yaw, roll` в градусах.

## Лицензия

Код написан независимо. Проект не связан с Valve. Для работы со сторонними играми используются локальные файлы владельца. Лицензия проекта [MIT](LICENSE) не распространяется на эти файлы.
