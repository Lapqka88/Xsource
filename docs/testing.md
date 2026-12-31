# Проверка сборки и диагностика

## Полигон

Подготовьте [проект](polygon.md). В корне репозитория выполните следующие команды.

```powershell
cargo test -p xsource --release --locked --test project_pipeline surface_bank_is_local_and_survives_export
cargo test -p xsource-renderer --release --locked --example pack_beach
cargo test -p xsource-renderer --release --locked detail_levels_preserve_fallback_and_solid_geometry
cargo run -p xsource-renderer --release --locked --example polygon -- --check .local/Polygon
```

Проверка проходит 13 точек обычной капсулой игрока с настройками из манифеста. Ожидается вход в станцию, выход к дороге и подъём к краю воронки. Каждая точка ограничена 1100 шагами. Проверяются здоровье, отсутствие свободного полёта, четыре варианта шагов, два зацикленных источника и ненулевой стереобуфер. Необязательный каталог после пути проекта сохраняет копии сцен в точках 2, 5, 8, 11, 12. Для их съёмки скопируйте манифест и каталог XHD в отдельную папку проверки, затем поместите нужную копию под именем `levels/sector.xscene` в той же папке. Оригинальный проект не меняется.

При указании каталога проверка также сохраняет `viewgate-close.xscene` на подходе к левой створке. Проверяются индексы граней, координаты, нормали, ссылки на материалы и все три позиции каждого списка LOD.

В папке готовой сборки запустите Player. Для замера у ворот оставьте мышь неподвижной. Прогрев составляет 60 кадров. Разрешение, метод сглаживания и режим света для остальных профилей приведены в [выпуске 26](devlog/26-polygon.md).

```powershell
.\xsource-player.exe .\xproject.json --defaults --no-hud --uncapped --size 1920x1080 --path-tracing --upscale dlaa --ui-capture gate.png --at 1.65
.\xsource-player.exe .\xproject.json --defaults --no-hud --uncapped --size 1672x940 --path-tracing --upscale dlss --fps-bench 240
```

## Sandbox 1.5.1

```text
xsource-player.exe --size 1536x850 --defaults --upscale native --sandbox --seed 731 --span 1024 --sun 37 --start meadow --range shell --barricade --uncapped --fps-bench 600 --shots 4
xsource-player.exe --size 1536x850 --defaults --upscale native --sandbox --seed 731 --span 1024 --sun 37 --start meadow --range shell --barricade --fire-frame --check-sandbox --no-hud --at 1.4 --ui-capture return.png
```

`--shots` принимает от 1 до 64 и требует `--fps-bench` и `--range`. После 60 кадров прогрева Player запрашивает следующий выстрел при готовности оружия. Сверяйте фактическое число выстрелов с заказанным и пик частиц. Замер заканчивается по числу кадров, поэтому для короткой серии на быстром GPU может потребоваться увеличить длину замера. Один выстрел по-прежнему можно задать через `--fire-frame`.

Второй запуск проходит через F12 в обе стороны. Проверяйте строки о двух переходах и результат на кадре. Детали и [сравнения на RTX 3080](devlog/25-air.md).

## Sandbox 1.5

Из каталога сборки с настроенными [пакетами](world-materials.md) запустите следующие опыты. При сравнении используйте одинаковый набор пакетов и установленное разрешение материалов.

```sh
xsource.exe --defaults --forest --seed 731 --span 1024 --start forest --sun 37 --size 1536x850 --upscale native --live-bench 360
xsource.exe --defaults --forest --seed 731 --span 1024 --start forest --sun 37 --size 1536x850 --upscale native --live-bench 3600 --sweep
xsource-player.exe --defaults --sandbox --seed 731 --span 1024 --start meadow --sun 37 --size 1536x850 --upscale native --range shell --barricade --uncapped --fps-bench 360 --fire-frame
xsource-player.exe --defaults --sandbox --seed 731 --span 1024 --start meadow --sun 37 --size 1280x720 --upscale native --range shell --barricade --no-hud --ui-capture burst.png --fire-frame --at 0.37
```

Первый опыт измеряет 360 кадров Studio без окна после прогрева в 30 кадров. Для контрольного прогона в старой долине добавьте `--valley5`. Во втором опыте камера повторяет шестисекундную дугу, симуляция продвигается на один такт за кадр. Для фильма замените `--live-bench 3600` на `--record forest.mp4 --duration 6`. Потребуется FFmpeg.

При наличии меток времени GPU в отчёте видны проход мира, реконструкция с выводом и суммарный P95 первых 1024 измеряемых кадров или меньшей выборки. P95 подачи включает ожидание места в очереди. В Player отсчёт начинается после 60 кадров. Уберите `--fire-frame`, чтобы снять базовый результат без подрыва. Частота в окне зависит от композитора и режима синхронизации. Отдельно проверяйте строку пропущенного времени симуляции. [Результаты](devlog/24-sandbox.md).

## Река с насыпью в Studio

```sh
cargo run --release --locked --bin xsource -- --defaults --forest --seed 731 --span 2048 --start river --sun 37 --weir --at 4 --size 2560x1440 --upscale native --live-bench 600
```

Для сравнения поменяйте только `native` на `quality` или `dlss`. Для DLSS нужен исполняемый файл с поддержкой NGX и доступной библиотекой. Сверьте фактическое разрешение, активный алгоритм и состояние NGX в журнале. После 30 кадров прогрева счётчик учитывает 600 кадров с шагом симуляции на каждый. Среднее включает ожидание завершения GPU в конце серии. P95 и P99 относятся к подготовке и отправке команд. В этом режиме отсутствуют окно, интерфейс и вывод на монитор.

В Studio параметр `--weir` предназначен для долины при съёмке и измерениях. По умолчанию камера находится у насыпи. В Player режим `--check-weir` нужен для [отдельного опыта вдали от игрока](simulation/testing.md#насыпь-и-течение). [Результаты на RTX 3080](simulation/benchmarks.md#насыпь-в-sandbox-141).

## Sandbox 1.4

Для кадров с местной коллекцией задайте `$game`, `$workshop` и `$items` — каталог с gameinfo.txt, корень Workshop и подготовленный JSON. Создайте каталог `.local` для результатов. Уберите `--definitions $items`, если дополнительного каталога нет.

```powershell
cargo run -p xsource --release --locked --example workshop_check -- "$game" "$workshop" "$items" --field
$common = @('--sandbox','--seed','731','--span','1024','--sun','37','--start','meadow','--size','1600x900','--defaults','--upscale','native','--at','1.25','--actors',$game,'--workshop',$workshop,'--definitions',$items)
xsource-player @common --actor models/weapons/w_iwp_ak103.mdl --menu --ui-capture .local/menu.png
xsource-player @common --actor models/weapons/w_iwp_ak103.mdl --console --ui-capture .local/console.png
xsource-player @common --actor models/weapons/w_iwp_ak103.mdl --ui-capture .local/hip.png
xsource-player @common --actor models/weapons/w_iwp_ak103.mdl --aim --ui-capture .local/aim.png
xsource-player @common --actor models/weapons/w_iwp_awm.mdl --aim --ui-capture .local/scope.png
```

Сравните положение рук и прицела на двух кадрах АК-103. Для AWM проверьте отметку **10×**. Прослушивание меню проверяйте отдельно в интерактивном окне. Строка «Звуки меню из локальных ресурсов 3/3» подтверждает декодирование. Проверьте повторный вход в игру через **Esc**, вызов консоли на паузе и в игре, ввод `help`, историю и возврат через **F9** после **F5**. [Опыт без игровых файлов](simulation/testing.md#насыпь-и-течение).

## Общая песочница

`cargo test --release --locked -p xsource --test structures --test ordnance --test wild_play` проверяет соединения, полёт и взаимодействие с долиной. Для проверки следов выполните также `cargo test --release --locked -p xsource --lib surf_washes` и `cargo test --release --locked -p xsource --lib generated_stone`.

В Player запустите `--sandbox --start meadow --seed 731 --span 1024 --sun 37 --range shell --fire-frame --at 0.63 --check-sandbox --ui-capture sandbox.png`. После начального кадра Player дважды вызывает тот же переход, что и **F12**, и снимает долину после возврата. В журнале должны смениться названия сцен. Проверьте количество оторванных досок и следов. При подключении `--actors` с `--workshop` флаг каталога после возврата должен быть `true`. [Условия и кадры](devlog/21-sandbox.md).

## Проверить полигон

Запустите `cargo test --release --locked -p xsource --test ordnance -- --nocapture`. Для проверки графики используйте `--forest --seed 731 --span 1024 --start meadow --range shell --fire-frame --at 0.5 --ui-capture shot.png` в Player. С ключом `--range` выстрел происходит в начале прогона. У обычной проверки оружия через `--actors` или `--ambush` сохраняется выстрел непосредственно перед захватом. [Кадры и условия](devlog/20-range.md).

## Копание в долине

Запуск `cargo run --release --locked --bin xsource-player -- --forest --start beach --earthwork --at 5.2 --ui-capture pit.png` повторяет ввод игрока и снимает результат. Для сравнения с прибоем замените `beach` на `surf`. Диагностика выводит число изменённых разрезов, нависающих интервалов, массу остатка и невязку объёма грунта. [Отдельные проверки физики](simulation/testing.md).

[Проект](../README.md) · [Первые шаги](guide.md) · [Графика](graphics.md) · [Результаты и ограничения](roadmap_hl2_rtx.md)

Команды выполняются из корня Xsource. Для тестов движка достаточно Rust и системного компоновщика. Для проверки шейдеров в работающем приложении нужен GPU.

## Дуэль и арсенал

```powershell
cargo test --release --locked -p xsource --test addon_trials
cargo run --release --locked -p xsource-studio --example rt_resume
cargo run --release --locked --bin xsource-player -- --walk --ambush --fire-frame --rtx --defaults --upscale native --size 1280x720 --at 0.70 --ui-capture .local/duel.png
cargo run --release --locked -p xsource --example workshop_check -- "$game" "$workshop" ".local/items.json" --catalog
cargo run --release --locked -p xsource --example workshop_check -- "$game" "$workshop" ".local/items.json" --field
```

Первый тест использует собственные модели. Во втором нужен GPU с Ray Query. Сравниваются кадр после смены позы без трассировки и её повторного включения и контрольный кадр после загрузки той же позы. Оба используют одинаковый номер шумового отсчёта. Дополнительно сравниваются RT и три отскока. Для проверки SSAO одна и та же камера снимает зал, предмет, оружие и их наложение. Отключены свечение, зерно, резкость, тени и FXAA. В области перекрытия добавление предмета не должно менять цвет оружия, а выключение SSAO должно его менять. В третьей команде `--fire-frame` нажимает спуск на один такт после указанного времени. Команда с `--catalog` загружает по очереди местные модели с геометрией. Для кадра с прицелом добавьте `--aim` к команде Player. После перемотки будут выполнены ещё 14 тактов. Последняя команда требует [местные аддоны](guide.md#локальные-аддоны), совместимый костюм и миникоптер. Она проверяет сборку сцен, отдельные действия, движение и стереомикс. Подробности и ограничения есть в [выпуске 17](devlog/17-workshop.md).

## Проверить походку и каталог

```powershell
cargo test --release --locked -p xsource --test walk
cargo run --release --locked -p xsource --example walk_probe
cargo run --release --locked --bin xsource -- --walk --shove 185 --at 1.8 --render .local/impact.png --size 1440x810 --upscale native
cargo run --release --locked --bin xsource -- --walk --shove 185 --duration 9 --record .local/recovery.mp4 --size 1440x810 --upscale native
```

[Показания по шагам](simulation/testing.md#ходьба-npc) можно сверить с [выпуском 16](devlog/16-walk.md). Для записи видео нужен FFmpeg. Для проверки на местных данных укажите свою папку с `gameinfo.txt`.

```powershell
cargo run --release --locked -p xsource --example actor_check -- "$game"
cargo run --release --locked -p xsource --example walk_probe -- --map "$game/maps/d1_trainstation_01.bsp" "$game"
cargo run --release --locked --bin xsource-player -- --actors "$game"
```

Первый пример перебирает три [группы персонажей](guide.md#выбор-персонажа), проверяет загрузку и конечность координат вершин. Для совместимого скелета он ждёт минимум два шага за 90 тактов. Для осмотра проверяет три такта. Второй пример считает подключённые скелеты при загрузке карты, активные через секунду и отдельно проверяет одну модель на маршруте. Оба опыта идут без GPU. Они не оценивают внешний вид каждой модели.

## Проверить активный манекен

Выполните [тесты без окна](simulation/testing.md#активный-манекен). На стенде Studio параметр `--shove` задаёт неотрицательный импульс в центр груди в Н·с после 24 тактов. `--at` задаёт время от запуска сцены. Если начать запись после толчка, он не повторится. Для роликов установите FFmpeg или задайте переменную `XSOURCE_FFMPEG`, укажите свободное имя MP4.

```powershell
cargo run --release --locked --bin xsource -- --motion --shove 42 --record .local/step.mp4 --duration 2.4 --size 1440x810 --upscale native
cargo run --release --locked --bin xsource -- --motion --shove 185 --record .local/fall.mp4 --duration 4.5 --size 1440x810 --upscale native
```

Первый ролик содержит 144 кадра, второй — 270 при 60 Гц. [Дневник](devlog/15-motion.md) показывает положения тела для сравнения, [пример MCP](mcp.md#толчок-на-стенде) даёт показания по тактам.

## Проверить берег

Для проверки производительности при затоплении используйте `cargo run --release --locked --bin xsource -- --coast --surge --at 3.5 --live-bench 300 --upscale native --size 1440x810`. Сравнивайте с тем же отрезком времени и тем же числом кадров. [Условия и результаты замера](simulation/benchmarks.md#расчёт-наката-с-отрисовкой).

Снимите два вида из [руководства по графике](graphics.md#берег) в одинаковом разрешении. Сверьте кромку воды, положение валунов, рельеф, направление теней и блики на песке в Studio и Player. На снимке Player видна точка прицела. Кадры без интерфейса сохраняйте через `--render`. Счётчик `--bench` измеряет повторную отрисовку неподвижного состояния. [Проверки физики](simulation/testing.md) и [замеры](simulation/benchmarks.md) идут отдельно.

[Проверка переноса песка](simulation/testing.md#порция-песка) связывает состояние руки и камней с грунтом, взвесью и выносом за границу. [Параметры съёмки смыва](devlog/03-beach.md) подходят для сравнения одного и того же камня до и после наката.

Для [проверки испытаний и влажности](simulation/testing.md#мокрые-поверхности-и-испытания) сохраните контрольную точку с галькой в руке через `F5`. Бросьте камень в цель, вернитесь через `F9` и повторите с другим углом. Отдельно проверьте, как мокрый камень поворачивается после подъёма.

Для замера с работающей симуляцией используйте `cargo run --release --locked --bin xsource -- --coast --take lift --size 1440x810 --upscale native --live-bench 350`. После 30 кадров прогрева на каждые 1/60 секунды мира приходится один кадр. До остановки таймера программа ждёт выполнения всей очереди GPU. В `submit p95` входит работа CPU до отправки кадра, включая ожидание свободного места в очереди. Окно, ввод с устройств и кодирование исключены.

## Проверить материалы

Запустите `cargo test --release --locked -p xsource-renderer --example pack_beach` для проверки блоков BC, фильтрации цвета и нормалей. По [инструкции](beach-materials.md) соберите комплект и проверьте его на GPU. Сравните [одинаковые ракурсы](devlog/07-textures.md) в режимах `8k` и `off`. Для проверки отказа укажите через `XSOURCE_BEACH_PACK` короткий тестовый файл. Игра должна вывести причину и показать встроенные материалы.

## Проверить мастерскую

Запустите `cargo test --release --locked -p xsource --test workshop`. Тесты выбирают полотно через прицел и проверяют зажим, захват и два продолжения одного пожара из сохранённого состояния. Для проверки графики выполните [обе команды съёмки](graphics.md#мастерская-у-воды). При ручной проверке вернитесь к сохранению, поменяйте силу ветра и сравните движение мокрого и сухого края. [Протокол измерений](simulation/testing.md#мастерская-у-воды).

## Без установленной игры

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --release --locked -- -D warnings
cargo test --workspace --release --locked
cargo run --release --locked -p xsource --example inspect -- examples/test_chamber.vmf
```

Проверьте, что у карты есть объекты и треугольники. При отсутствии контента Source ожидаются запасные материалы. Для интерактивной проверки выполните следующую команду.

```sh
cargo run --release --locked --bin xsource -- examples/test_chamber.vmf
```

Выделите объект, переместите его, нажмите `Ctrl+Z` и `Ctrl+Y`. Сохраните копию в новый файл `.xscene`, повторно откройте и сверьте координаты. Перейдите в игру через `F5` и вернитесь в редактор через `Esc`. Исходный VMF должен остаться без изменений.

## Симуляция и материалы

[Проверки физики](simulation/testing.md) охватывают шаг времени, контакты, угловой импульс, стопки и деформируемый грунт. Для сравнения используйте [таблицу условий и результатов](simulation/benchmarks.md). Нагрузка процессора и полное время кадра измеряются отдельно.

## Снимки и время кадра

```sh
cargo run --release --locked --bin xsource -- --size 1280x720 --upscale native --render frame.png
cargo run --release --locked --bin xsource -- --size 1440x900 --tabs hierarchy,object,profiler --select 5 --upscale native --ui-capture studio.png
cargo run --release --locked --bin xsource-player -- --paused --size 1000x640 --upscale native --ui-capture player.png
cargo run --release --locked --bin xsource -- --size 1280x720 --upscale native --bench 300
```

`--render` сохраняет только сцену. При временном сглаживании или трассировке после первого кадра накапливаются ещё 16 кадров, если нет `--bench`. Команда `--ui-capture` открывает окно и включает панели интерфейса.

`--bench` измеряет отрисовку неподвижной сцены без окна. Загрузка, первый кадр и ещё 30 кадров прогрева исключены из среднего. Для сравнения запишите коммит, карту, камеру, GPU, драйвер, графический API, внутреннее и выходное разрешение, режимы света и сглаживания, число кадров и время в мс/кадр. Результат не учитывает ввод, игровую логику и интерфейс.

## Проверка на локальных данных Source 1

В PowerShell замените каталог своим. Начните с одной карты, затем по необходимости запустите обход всей папки.

```powershell
$game = 'C:\Games\Half-Life 2\hl2'
$map = "$game/maps/d1_trainstation_01.bsp"
cargo run --release --locked -p xsource --example inspect -- "$map" "$game"
cargo run --release --locked -p xsource --example timeline -- "$map" 100
cargo run --release --locked -p xsource --example timeline -- "$map" 100 3
cargo run --release --locked -p xsource --example probe -- "$game/maps" --ticks 120 --walk
cargo run --release --locked -p xsource --example routes -- "$game/maps"
```

| Инструмент | Что проверяет |
| --- | --- |
| [inspect](../crates/engine/examples/inspect.rs) | Чтение файла, геометрию, модели и материалы |
| [timeline](../crates/engine/examples/timeline.rs) | Состояние симуляции за заданное время. Последнее число во втором запуске задаёт пропуск на 3-й секунде |
| [probe](../crates/engine/examples/probe.rs) | Импорт файлов BSP и заданное число тиков с тестовым вводом без GPU |
| [routes](../crates/engine/examples/routes.rs) | Принудительные события `Enable` и `ChangeLevel` для каждого выхода, поиск целевой карты, выбор позиции и проверку после переноса |
| [materials](../crates/engine/examples/materials.rs) и [rig](../crates/engine/examples/rig.rs) | Отдельные материалы и скелеты моделей |

В отчёте `routes` метка `NO_FREE_HULL` означает, что перебор точек в исходном триггере не дал свободного места стоящему игроку. Тогда тест берёт центр объёма. Проверка перехода не доказывает, что до него можно дойти в обычной игре.

Для проверки на GPU выполните отдельно обе команды.

```powershell
cargo run --release --locked --bin xsource -- "$map" --size 1280x720 --upscale native --render map.png
cargo run --release --locked --bin xsource-player -- "$game" --level d1_trainstation_01 --size 1280x720 --upscale native --at 96 --ui-capture arrival.png
```

## Обход карт на GPU

Скрипт [check-render.ps1](../tools/check-render.ps1) для PowerShell 7 использует локальную release-сборку Studio. Соберите её после изменения кода. Чтобы снять все BSP в папке, уберите параметр `-Filter` вместе с его значением.

```powershell
cargo build --release --locked -p xsource-studio
./tools/check-render.ps1 -Maps "$game/maps" -Filter 'd1_canals_*.bsp'
./tools/check-render.ps1 -Maps "$game/maps" -Filter 'd1_canals_*.bsp' -RayTracing
```

По умолчанию кадры снимаются в размере 960 × 540 с TAAU native. Для другого размера укажите `-Width 1280 -Height 720`. В новом каталоге `.local/render-…` появятся снимки и журналы. Сводка `report.csv` содержит имя карты, результат, состояние Ray Query и размер PNG.

| Результат | Значение |
| --- | --- |
| `ok` | Приложение завершилось успешно, PNG записан в запрошенном режиме |
| `empty` | Исходный BSP имеет размер 0 байт |
| `error` | Приложение завершилось с ошибкой или не создало непустой PNG |
| `fallback` | Запрошена трассировка, но в журнале нет подтверждения её включения |

При ошибке, переходе на резервный режим или отсутствии успешных кадров скрипт завершает работу с ошибкой. Для полного обхода оставьте достаточно места под PNG. Для оценки качества откройте кадры и проверьте их визуально.

## Что приложить к сообщению о проблеме

Укажите версию Xsource, имя карты, способ запуска, момент воспроизведения, ожидаемый и фактический результат. Для визуальной ошибки добавьте снимок и настройки. Уберите из журналов и скриншотов личные пути. Игровые архивы, исходные карты и сцены со сторонними ресурсами оставьте локально.

## Проверка Beach5

`cargo test --release --locked -p xsource --test workshop -- --nocapture` проверяет подбор ткани, контрольную точку пожара, переливание и тушение прибоем. Сопоставьте [контрольные кадры](devlog/08-circuit.md) и численную [проверку баланса](simulation/testing.md#струя-и-перелив).

## Долина

Для повторения [трёх кадров Wilds 6](devlog/19-glades.md) установите [материалы мира](world-materials.md) и выберите 4K. В следующей команде заменяйте `forest` после `--start` на `meadow` и `ridge`, каждый раз указывая новое имя выходного файла.

```sh
cargo run --release --locked --bin xsource-player -- --size 1920x1080 --defaults --upscale native --forest --seed 731 --span 4096 --sun 54 --start forest --at 0.4 --ui-capture .local/grove.png
```

В движении проверьте переход от отдельных листьев к целым побегам, тени под кронами и край дальнего леса с перевала. При подходе к стволу проверьте, что прицел по-прежнему находит дерево в упор. Тест `trunk_blocks_the_player_falls_by_gravity_and_persists_across_streaming` в `wild_play` проверяет контакт, рубку и возврат после выгрузки.

```sh
cargo build --release --locked -p xsource-studio --bins
cargo test --release --locked -p xsource --test wild --test wild_play --test wild_legacy
cargo test --release --locked -p xsource --test wild -- --ignored --nocapture
cargo run --release --locked --bin xsource-world -- --map valley.png
cargo run --release --locked --bin xsource -- --forest --start river --sun 34 --size 1280x720 --render river.png
```

Большая проверка проходит 200 миров со стороной 1024 м. В каждом проверяются русло и десять точек старта. Для проверки рельефа и границ леса повторите [кадры перевала и верховьев](devlog/11-highlands.md) в сборке выпуска. Отдельно запустите Player, проверьте взятие предмета и падение дерева, затем перейдите к прибою по **8**. [Условия проверки](devlog/09-valley.md) · [Комплект для проверки с моделями](world-materials.md).

## Проверка обработки кадра

Сохраните `examples/test_chamber.vmf` через `--render` с `--size 960x540 --upscale quality`. Повторите с `--saturation 0`. У серого кадра без выделения значения R, G и B совпадают. Повторите с FXAA и одной изменённой настройкой резкости. Для грунта см. [сценарии с валуном](devlog/12-stones.md).

## Проверка редактора на видеокарте

Команда запускает две проверки без окна. Нужен графический адаптер с поддержкой рендера Xsource.

```sh
cargo test --locked --release -p xsource-studio --bin xsource session_tests -- --ignored --test-threads=1 --nocapture
```

Первая проверяет выбор и перемещение, отмену и повтор, копию Xscene и переход в игру и обратно. Вторая проверяет карту долины, погоду и историю. Отдельно откройте [оба ракурса Studio](devlog/13-studio.md) в обычном окне, проверьте захват курсора, размеры панелей и чтение чисел. Для DLSS проверяйте строку «Реконструкция» после первого кадра. На сборке без NGX сначала проверьте FSR и запасной режим.

## Проверка MCP

Пример для PowerShell 7 под Windows. Нужен Python 3.9 или новее с включёнными проверками `assert`. [Клиент проверки](../tools/check-mcp.py) запускает сервер через стандартные потоки процесса во временном каталоге. Устанавливать [подключение Codex](mcp.md) для проверки не требуется.

```powershell
cargo test --release --locked -p xsource-mcp
cargo build --release --locked -p xsource-mcp
$target = (cargo metadata --no-deps --format-version 1 --locked | ConvertFrom-Json).target_directory
$server = Join-Path $target 'release/xsource-mcp.exe'
python -X utf8 tools/check-mcp.py $server
```

Вариант без GPU проверяет список инструментов, отказы на недопустимых запросах, перемещение и отмену, сохранение копии, её открытие, волну, рубку и возврат в режим правки. При успехе последняя строка содержит `OK`.

Для проверки [двух кадров с дубом](devlog/14-woodland.md#одно-дерево-до-и-после-рубки) на видеокарте задайте новый каталог. Переменные окружения указывайте в том же окне PowerShell. Первые две строки нужны для сравнения с установленным [комплектом материалов](world-materials.md).

```powershell
$env:XSOURCE_WORLD_PACK = (Resolve-Path .local/Wilds/materials/world.xmat).Path
$env:XSOURCE_WORLD_TEXTURES = '2k'
python -X utf8 tools/check-mcp.py $server --render .local/tree-test
```

Клиент сравнивает параметры камеры и проверяет, что содержимое `standing.png` и `felled.png` различается. Вручную проверьте положение ствола относительно соседних деревьев. Одно различие байтов может быть вызвано движением листвы.
