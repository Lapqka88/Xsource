# Проверка сборки и диагностика

[Проект](../README.md) · [Первые шаги](guide.md) · [Графика](graphics.md) · [Результаты и ограничения](roadmap_hl2_rtx.md)

Команды выполняются из корня Xsource. Для тестов движка достаточно Rust и системного компоновщика. Для проверки шейдеров в работающем приложении нужен GPU.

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

## Что приложить к сообщению о проблеме

Укажите версию Xsource, имя карты, способ запуска, момент воспроизведения, ожидаемый и фактический результат. Для визуальной ошибки добавьте снимок и настройки. Уберите из журналов и скриншотов личные пути. Игровые архивы, исходные карты и сцены со сторонними ресурсами оставьте локально.
