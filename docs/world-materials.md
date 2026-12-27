# Материалы для генератора мира

Исходники получены из [Poly Haven](https://polyhaven.com/) на условиях [CC0](https://polyhaven.com/license). Игре достаточно локальных файлов. Исполняемый код из моделей не используется.

| Применение | Исходники | Авторы |
| --- | --- | --- |
| Лесной грунт | [Forest Ground 04](https://polyhaven.com/a/forest_ground_04) | Rob Tuytel, Rico Cilliers |
| Листовой опад | [Leaves Forest Ground](https://polyhaven.com/a/leaves_forest_ground) | Dario Barresi, Dimitrios Savva |
| Влажная земля | [Mud Forest](https://polyhaven.com/a/mud_forest) | eye-candy.xyz |
| Луг | [Leafy Grass](https://polyhaven.com/a/leafy_grass) | Charlotte Baglioni |
| Мох и снег | [Mossy Rock](https://polyhaven.com/a/mossy_rock), [Snow 02](https://polyhaven.com/a/snow_02) | Rob Tuytel |
| Склоны | [Cliff Side](https://polyhaven.com/a/cliff_side) | James Ray Cock, Jenelle van Heerden, Dario Barresi |
| Кора | [Jolcham Oak Bark 01](https://polyhaven.com/a/jolcham_oak_bark_01) | Charlotte Baglioni |
| Карты хвои | [Fir Tree 01](https://polyhaven.com/a/fir_tree_01), [Pine Tree 01](https://polyhaven.com/a/pine_tree_01) | Rob Tuytel, Rico Cilliers |
| Карты листвы | [Tree Small 02](https://polyhaven.com/a/tree_small_02) | Rico Cilliers |
| Подлесок | [Fern 02](https://polyhaven.com/a/fern_02), [Grass Medium 01](https://polyhaven.com/a/grass_medium_01) | Rob Tuytel, Rico Cilliers |
| Травы и кустарники | [Grass Medium 02](https://polyhaven.com/a/grass_medium_02), [Shrub 01](https://polyhaven.com/a/shrub_01) | Rico Cilliers |
| Пни | [Tree Stump 01](https://polyhaven.com/a/tree_stump_01) | Rob Tuytel |
| Пляж | [Sand 03](https://polyhaven.com/a/sand_03), [Rock Surface](https://polyhaven.com/a/rock_surface), [Pine Bark](https://polyhaven.com/a/pine_bark) | Charlotte Baglioni, Amal Kumar, Dimitrios Savva |

## Автономная сборка

В PowerShell 7 выполните из корня проекта с Rust и curl.exe

```powershell
./tools/fetch-world.ps1
$env:XSOURCE_WORLD_PACK = (Resolve-Path .local/Wilds/materials/world.xmat).Path
```

[Скрипт](../tools/fetch-world.ps1) проверяет все 85 файлов по [SHA-256](../tools/world-materials.sha256). Для повторной проверки кэша используйте `-VerifyOnly`, для сборки из него без доступа к сети используйте `-Offline -Out .local/ДругаяСборка/materials/world.xmat`. Существующие комплекты не заменяются. Загрузка составляет 846 436 336 байт. Пять наборов геометрии хранятся рядом с комплектом в подкаталоге `plants`.

В `world.xmat` находятся 19 слоёв 4096 × 4096. Цвет записан в sRGB, прозрачность или высота в альфа-канале, нормали XY, затенение и шероховатость в двух текстурах BC5. Песок уменьшен с 8192 × 8192, кора дуба с 4096 × 8192. Средний цвет листвы при уменьшении взвешен по площади видимой части. Контрольные суммы проверяются при чтении уровней. Полный файл занимает 1 275 072 908 байт.
