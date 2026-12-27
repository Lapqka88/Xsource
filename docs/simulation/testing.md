# Как проверять физику

[Диагностика проекта](../testing.md) · [Числа для сравнения](benchmarks.md) · [Берег](coast.md)

## Без графического адаптера

Команды выполняются из корня репозитория.

```sh
cargo test --release --locked -p xsource --test simulation_clock
cargo test --release --locked -p xsource --test physics
cargo test --release --locked -p xsource --lib coast
cargo test --release --locked -p xsource --test coast
cargo run --release --locked -p xsource --example physics_bench
cargo run --release --locked -p xsource --example inspect -- examples/test_chamber.vmf
```

- Проверьте, что при другой частоте отрисовки сохраняются число тиков, конечная поза и однократное действие между кадрами.
- Для внешнего удара запишите массу, плечо и импульс. Сравните изменение линейного и углового моментов. Дайте телам успокоиться, затем проверьте пробуждение.
- Для песка сравните высоту до и после нагрузки, измерьте объём лунки, бортов и эквивалент пор. Повторите опыт с новым предметом. В регрессионном тесте малый шар опускается ниже исходного уровня больше чем на 6,5 см.
- Запишите среднее, P50, P95 и P99 после прогрева. Сохраните параметры запуска, версию кода и число активных тел. Отдельно укажите максимальный шаг и потерянное время.

## Берег целиком без окна

```sh
cargo run --release --locked -p xsource --example coast -- --ticks 1800 --warmup 120
cargo run --release --locked -p xsource --example coast -- --surge --ticks 1000 --warmup 120
cargo run --release --locked -p xsource --example coast -- --save beach.xscene
```

Для нового файла укажите свободное имя с расширением `.xscene`. После записи пример перечитывает копию и проверяет признак берега и число треугольников. Вариант `--trace` печатает положение, массу, скорость и высоту над песком для самых быстрых тел. В тесте `thin_shells_remain_above_moving_berms_on_the_full_beach` проверяются все динамические тела сцены на каждом из первых 150 шагов. Погрешность по высоте центра ограничена 3,5 см ниже поверхности.

Флаг `--surge` запускает волну после прогрева. Сравните `wettest_start_m` с глубиной в начале, `residual_l` с общим объёмом и расходом. Для проверки замкнутого водоёма и отдельного наката запустите `cargo test --release --locked -p xsource --lib coast::sea -- --nocapture`. В отчёте высота над дном дана в метрах, остаток баланса в м³. Тест `shared_faces_and_open_boundary_do_not_depend_on_the_pool_size` сравнивает вычисления на одном и трёх потоках после 65 тиков. `swash_foam_needs_motion_and_a_stranded_patch_decays` сначала проверяет покой, затем возбуждает струю и измеряет затухание пены на освободившемся участке.

## Повтор ввода

```sh
cargo run --release --locked -p xsource --example coast -- --take lift --warmup 0 --ticks 350
cargo run --release --locked --bin xsource -- --coast --take lift --at 5.5 --upscale native --render imprint.png
cargo run --release --locked --bin xsource-player -- --coast --take roll
```

В `coast/take.rs` хранятся углы камеры, оси ходьбы и кнопки. Объекты выбираются обычным лучом, положение камня и глубина следа вычисляются при каждом запуске. Сравните результаты запуска с шагом в один и три тика. Для съёмки сбоку дополнительно укажите `--camera -102 -156 69 22 42` в Studio. Отдельно запустите `--coast` без повтора и отпустите камень в другом месте.

## Порция песка

```sh
cargo run --release --locked -p xsource --example coast -- --take pour --warmup 0 --ticks 310
cargo run --release --locked -p xsource --example coast -- --take coat --surge --warmup 0 --ticks 560
cargo test --release --locked -p xsource --test coast
```

В строке `balance` указаны объём в руке, число порций и отложений. Счётчики `stuck` и `washed` накапливают события за всё время. Один и тот же песок может осесть и затем смыться. Для баланса складывают только текущий запас, возврат на землю и переход во взвесь. Погрешность в миллилитрах напечатана в `residual`. Дополнительно тесты сопоставляют запасы сухого вещества с изменением грунта после осаждения и с выносом в море.

## Мокрые поверхности и испытания

```sh
cargo test --release --locked -p xsource --lib intermediate_wetness -- --nocapture
cargo test --release --locked -p xsource --lib wet_band
cargo test --release --locked -p xsource --test coast wet_scoop
cargo test --release --locked -p xsource --test coast beach_trials
```

Первая проверка сравнивает [три состояния песка](benchmarks.md#как-влажность-меняет-отклик-песка), вторая поворачивает частично смоченный камень на 180°. Третья учитывает воду в порах при переносе пробы на сухой участок. Четвёртая запускает один бросок из контрольной точки в двух разных режимах и сопоставляет место удара. Ручная проверка приведена в [руководстве](../guide.md#испытания-на-берегу).

## Сборка целиком

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --release --locked -- -D warnings
cargo test --workspace --release --locked
cargo build --workspace --release --locked
```

Для визуальных изменений дополнительно запустите обе программы на рабочем адаптере. Сравните одинаковый момент и камеру с [контрольными действиями](coast.md). Проверьте движение, паузу, перезапуск, сохранение копии и повторную загрузку. Отделяйте фактические кадры от расчёта без окна.

## Мастерская у воды

```sh
cargo test --release --locked -p xsource --lib lab:: -- --nocapture
cargo test --release --locked -p xsource --test workshop
cargo run --release --locked -p xsource --example coast -- --camp --take douse --warmup 0 --ticks 361
```

Повторите последнюю команду с `fire`, `soak` и `hearth`. Для `hearth` увеличьте длительность до 461 тика. Строки `camp` показывают цель, мощность пламени на древесине и ткани, максимум температуры на древесине, воду в полотнах, число оставшихся граней, частиц и невязку баланса воды. Номер `t` отсчитывается с нуля. Сопоставляйте равные номера. При тушении после нагрева количество воды растёт, пламя гаснет. У сухого контроля появляются отверстия. Для полена проверьте выделение тепла после отпускания кнопки. [Измерения](benchmarks.md#мастерская-у-воды).

## Текстуры Beach5

Соберите [комплект](../beach-materials.md). При запуске профиля 8K в журнале ожидаются размеры 8192 и 4096. В 4K или 2K все стороны должны быть одинаковыми. Для проверки фильтрации на малых уровнях запустите `cargo test --release --locked -p xsource-renderer --example pack_beach`. Проверьте сцены `--coast` и `--camp` с горячим поленом и мокрой тканью. У движущегося камня прожилки должны оставаться на той же грани. [Контрольный ракурс](../devlog/07-textures.md).

## Струя и перелив

`--test workshop` сравнивает массу каждой составляющей струи с порциями в полёте, приёмниками и стоком. Допуск 0,00002 кг на компонент. Тест `surge_extinguishes_timber_and_returns_displaced_liquid_to_the_shore` сравнивает запас жидкости до и после прихода волны. К поступлению и выносу добавляется ещё не переданный на берег остаток. Для подробностей включите `-- --nocapture`. [Результаты и ракурсы](../devlog/08-circuit.md).

## Сгенерированный мир

`cargo test --release --locked -p xsource --test wild_play -- --nocapture` проверяет перемещение камеры, падение дерева, перенос грунта, плавание и расход на границах. Для повторения с геометрией установите [локальный комплект](../world-materials.md). Дополнительная проверка 200 карт запускается отдельно через `cargo test --release --locked -p xsource --test wild -- --ignored --nocapture`.

В Wilds 4 добавьте `cargo test --release --locked -p xsource --test wild_legacy` для старых карт. Для проверки геометрии и привязок рендера выполните `cargo test --release --locked -p xsource-renderer --lib wild::`, затем повторите [рендер перевала](../devlog/11-highlands.md) на GPU.

### Проверка камней

Выполните `cargo test --release --locked -p xsource --lib wild::boulder` для топологии трёх уровней детализации. Для проверки опоры, переноса материала, удара и возврата после телепорта используйте [команды из выпуска 12](../devlog/12-stones.md).

## Проверка погоды в редакторе

[Тест карты Studio](../testing.md#проверка-редактора-на-видеокарте) проверяет выбор точки без переноса старта, смену погоды и её отмену. В ручной проверке запустите игру с камеры, переключите **Tab** и измените графику. При освобождённом курсоре время должно продолжать идти.
