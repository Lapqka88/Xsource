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

Флаг `--surge` запускает волну после прогрева. Сравните `wettest_start_m` с глубиной в начале, `residual_l` с общим объёмом и расходом. Для проверки замкнутого водоёма и отдельного наката запустите `cargo test --release --locked -p xsource --lib coast::sea -- --nocapture`. В отчёте высота над дном дана в метрах, остаток баланса в м³.

## Сборка целиком

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --release --locked -- -D warnings
cargo test --workspace --release --locked
cargo build --workspace --release --locked
```

Для визуальных изменений дополнительно запустите обе программы на рабочем адаптере. Сравните одинаковый момент и камеру с [контрольными действиями](coast.md). Проверьте движение, паузу, перезапуск, сохранение копии и повторную загрузку. Отделяйте фактические кадры от расчёта без окна.
