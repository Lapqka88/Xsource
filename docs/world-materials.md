# Материалы для генератора мира

## Память объектов

При установленной библиотеке `habitats.xmat` можно оставить карты земли в 4К и ограничить старшие уровни текстур окружения. В PowerShell из каталога сборки выполните

```powershell
$env:XSOURCE_WORLD_TEXTURES = "4k"
$env:XSOURCE_HABITAT_TEXTURES = "2k"
.\xsource-player.exe --defaults --sandbox --seed 731 --span 1024 --start forest
```

Переменная `XSOURCE_HABITAT_TEXTURES` принимает `1k` и `2k`, верхняя граница всегда задаётся общим режимом. Чтобы вернуть общий режим, выполните `Remove-Item Env:XSOURCE_HABITAT_TEXTURES` и перезапустите Player. Состав и плотность леса сохраняются. В [нашей проверке](devlog/25-air.md) объём загрузки материалов биомов уменьшился с 2608 до 1456 МиБ. Для отдельной сцены берега действует `XSOURCE_BEACH_TEXTURES`.

## Дополнительные поверхности

В `field.xmat` входят 12 материалов [Poly Haven](https://polyhaven.com/license) с лицензией CC0. У каждого четыре исходные карты 4096 × 4096. Это цвет, нормаль OpenGL, карта ARM и высота. Хеши 48 JPEG записаны в [списке загрузки](../tools/field-materials.sha256).

| Где искать | Материалы |
| --- | --- |
| Кромка моря и мокрый песок | [Coast Sand 01](https://polyhaven.com/a/coast_sand_01), [04](https://polyhaven.com/a/coast_sand_04), [05](https://polyhaven.com/a/coast_sand_05), [Coast Sand Rocks 02](https://polyhaven.com/a/coast_sand_rocks_02), [Gravelly Sand](https://polyhaven.com/a/gravelly_sand) |
| Под кронами | [Forest Floor](https://polyhaven.com/a/forest_floor), [Forrest Ground 01](https://polyhaven.com/a/forrest_ground_01), [Forest Leaves 02](https://polyhaven.com/a/forest_leaves_02) |
| У ручья и после дождя | [Brown Mud 03](https://polyhaven.com/a/brown_mud_03), [Brown Mud Leaves 01](https://polyhaven.com/a/brown_mud_leaves_01) |
| Сухие тропы и скалы | [Dry Ground 01](https://polyhaven.com/a/dry_ground_01), [Rocky Terrain 02](https://polyhaven.com/a/rocky_terrain_02) |

Если у вас уже есть `world.xmat`, выполните из корня в PowerShell 7 следующие команды. Для другого расположения укажите `-Out` с путём к основному пакету. Скрипт создаёт рядом `field.xmat` и отказывается перезаписывать существующий файл.

```powershell
./tools/fetch-world.ps1 -FieldOnly
./tools/fetch-world.ps1 -FieldOnly -VerifyOnly -Offline
$env:XSOURCE_WORLD_PACK = (Resolve-Path .local/Wilds/materials/world.xmat).Path
$env:XSOURCE_WORLD_TEXTURES = '4k'
```

Для первой установки используйте `-Field` вместо `-FieldOnly`. Если пакет лежит отдельно, укажите полный путь к нему в `XSOURCE_FIELD_PACK`. Базовые 19 слоёв с добавкой дают 31 слой. С 16 дополнительными слоями `upland.xmat` из `tools/fetch-woodland.ps1` получится 47. При 4К добавка занимает 768 МиБ видеопамяти с mip-уровнями, при 2К около 192 МиБ. Для 2К задайте `XSOURCE_WORLD_TEXTURES=2k`. Файлы изображений и пакеты в Git не входят.

## Основной комплект

Основной комплект получен из [Poly Haven](https://polyhaven.com/) на условиях [CC0](https://polyhaven.com/license). Игре достаточно локальных файлов. Исполняемый код из моделей не используется.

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
./tools/fetch-world.ps1 -Habitats
$env:XSOURCE_WORLD_PACK = (Resolve-Path .local/Wilds/materials/world.xmat).Path
```

Для сборки основной библиотеки понадобится свободное место под 4,31 ГБ исходных файлов, 4,07 ГБ готовых данных, а также под сборку Cargo. Параметр `-Habitats` подключает [ещё 456 файлов](../tools/world-habitats.sha256). Всего проверяется 541 файл. Сборка использует конвертер на Rust и [meshoptimizer](https://github.com/zeux/meshoptimizer) через [meshopt](https://docs.rs/meshopt/0.6.2/meshopt/). Для конвертера нужен компилятор C++.

Без `-Habitats` [скрипт](../tools/fetch-world.ps1) проверяет 85 базовых файлов по [SHA-256](../tools/world-materials.sha256). Для повторной проверки кэша используйте `-VerifyOnly`, для пересборки библиотеки биомов из него без доступа к сети используйте `-Habitats -Offline -Out .local/ДругаяСборка/materials/world.xmat`. Существующие комплекты не заменяются. Базовая загрузка составляет 846 436 336 байт. Пять наборов геометрии хранятся рядом с комплектом в подкаталоге `plants`.

В `world.xmat` находятся 19 слоёв 4096 × 4096. Цвет записан в sRGB, прозрачность или высота в альфа-канале, нормали XY, затенение и шероховатость в двух текстурах BC5. Песок уменьшен с 8192 × 8192, кора дуба с 4096 × 8192. Средний цвет листвы при уменьшении взвешен по площади видимой части. Контрольные суммы проверяются при чтении уровней. Полный файл занимает 1 275 072 908 байт.

## Кора, грунт и листва долины

Для версии `valley2` и более новых карт можно дополнительно собрать три файла. Выполните в PowerShell 7 из корня проекта после базовой сборки.

```powershell
./tools/fetch-woodland.ps1
```

Команда сверяет 64 файла JPG и 13 архивов с [контрольными суммами](../tools/woodland.sha256). Параметр `-PrepareOnly` заполняет кэш, `-VerifyOnly` проверяет уже полученные данные. Для сборки без сети укажите `-Offline`. Каталоги задаются через `-Cache`, `-AtlasCache` и `-OutDir`. Существующие пакеты сохраняются, для новой сборки укажите свободный выходной каталог.

| Файл рядом с `world.xmat` | Содержимое |
| --- | --- |
| `upland.xmat` | 16 материалов по 4096 × 4096. В комплекте цвет, высота, нормаль, затенение и шероховатость |
| `flora.xmat` | 64 слоя по 1024 × 1024. Из исходных листьев и трав собраны веточки, соцветия, розетки и пучки травы. Прозрачные участки пропускают свет и в проходе теней |
| `canopy.xmat` | Ещё 16 слоёв по 1024 × 1024 для [ближних ветвей](devlog/14-woodland.md). В восьми слоях по четыре отдельных листа, в остальных восьми побеги с тремя концами |

Если рядом с `world.xmat` уже лежат `upland.xmat` и `flora.xmat`, соберите только добавку Wilds 5. Она занимает 67 112 264 байта. Хватает прежних 13 архивов ambientCG в кэше. Команды проверяют исходники и создают `canopy.xmat` в `.local/Wilds/materials`. Если ваш комплект находится в другом каталоге, укажите его через `-OutDir`.

```powershell
./tools/fetch-woodland.ps1 -CanopyOnly -VerifyOnly -Offline
./tools/fetch-woodland.ps1 -CanopyOnly -Offline
```

В полном наборе 80 слоёв листвы и травы. Параметр `XSOURCE_WORLD_TEXTURES=4k` позволяет загрузить кору и грунт в 4K. Вырезы растений сохраняют исходное разрешение 1K.

Материалы [Poly Haven](https://polyhaven.com/license) сгруппированы по назначению.

- Тропы и луга — [Grass Path 3](https://polyhaven.com/a/grass_path_3), [Rock Path](https://polyhaven.com/a/rock_path), [Aerial Grass Rock](https://polyhaven.com/a/aerial_grass_rock), [Grass Ground](https://polyhaven.com/a/grass_ground), [Rocky Trail 02](https://polyhaven.com/a/rocky_trail_02).
- Подстилка — [Forest Leaves 03](https://polyhaven.com/a/forest_leaves_03), [Forest Ground 05](https://polyhaven.com/a/forest_ground_05).
- Галька и русло — [Dry River Pebbles](https://polyhaven.com/a/dry_river_pebbles), [River Small Rocks](https://polyhaven.com/a/river_small_rocks), [Ganges River Pebbles](https://polyhaven.com/a/ganges_river_pebbles).
- Кора — [Trident Maple Bark](https://polyhaven.com/a/trident_maple_bark), [Bark Willow 02](https://polyhaven.com/a/bark_willow_02), [Bark Brown 02](https://polyhaven.com/a/bark_brown_02), [Japanese Hackberry Bark](https://polyhaven.com/a/japanese_hackberry_bark).
- Обнажения пород — [Marble Cliff 03](https://polyhaven.com/a/marble_cliff_03), [Mossy Sandstone](https://polyhaven.com/a/mossy_sandstone).

Исходники [ambientCG](https://docs.ambientcg.com/license/) под лицензией CC0 — [LeafSet016](https://ambientcg.com/view?id=LeafSet016), [LeafSet014](https://ambientcg.com/view?id=LeafSet014), [LeafSet024](https://ambientcg.com/view?id=LeafSet024), [LeafSet022](https://ambientcg.com/view?id=LeafSet022), [LeafSet017](https://ambientcg.com/view?id=LeafSet017), [LeafSet023](https://ambientcg.com/view?id=LeafSet023), [LeafSet020](https://ambientcg.com/view?id=LeafSet020), [Foliage003](https://ambientcg.com/view?id=Foliage003), [Foliage006](https://ambientcg.com/view?id=Foliage006), [Foliage004](https://ambientcg.com/view?id=Foliage004), [Foliage002](https://ambientcg.com/view?id=Foliage002), [LeafSet004](https://ambientcg.com/view?id=LeafSet004), [LeafSet010](https://ambientcg.com/view?id=LeafSet010).

Геометрию деревьев и кустов строит генератор. Снимки листьев дают форму и окраску отдельных побегов. Число слоёв в атласе не показывает число видов или отдельных сканов. На машине без дополнительных пакетов остаются базовые материалы и упрощённые силуэты.

## Состав библиотеки биомов

В каталоге `materials` рядом с файлом `world.xmat` конвертер создаёт ещё два файла.

- `habitats.xmat` занимает 2 734 706 888 байт. В нём 24 материала 4096 × 4096 и 67 материалов 2048 × 2048 из исходников 4K. Всего с базовыми поверхностями доступно 43 слоя в 4K и 67 в 2K. Переменная `XSOURCE_WORLD_TEXTURES` задаёт верхнюю границу разрешения. Поддерживаются `4k` по умолчанию, `2k`, `1k` и `off`.
- `habitats.xveg` занимает 57 848 832 байта. Конвертер проверяет геометрию, подготавливает три уровня детализации и точки для выпуклых оболочек. В первой сборке получилось 1 253 737, 279 404 и 40 915 треугольников соответственно. Суммы относятся к одному экземпляру каждого меша во всей библиотеке. Реальная нагрузка зависит от камеры.

В таблице приведены исходные модели из [каталога Poly Haven](https://polyhaven.com/models), включая сканы, модели с процедурными ветвями и плоскости с маской прозрачности. Один исходник может содержать целую группу трав или несколько отдельных камней. Точное число вариантов учтено до выбора биома и поворота экземпляра. Уменьшенные копии одного меша не учитываются в общем числе вариантов. Материалы можно использовать по [CC0](https://polyhaven.com/license).

| Набор | Авторы и участники | Мешей | Треугольников до обработки |
| --- | --- | ---: | ---: |
| [Bark Debris 01](https://polyhaven.com/a/bark_debris_01) | Greg Zaal, Jenelle van Heerden | 4 | 193406 |
| [Boulder 01](https://polyhaven.com/a/boulder_01) | Rico Cilliers | 1 | 66122 |
| [Celandine 01](https://polyhaven.com/a/celandine_01) | Rob Tuytel, Rico Cilliers | 5 | 8966 |
| [Cheiridopsis Succulent](https://polyhaven.com/a/cheiridopsis_succulent) | James Ray Cock, Jenelle van Heerden | 9 | 82438 |
| [Coast Land Rocks 02](https://polyhaven.com/a/coast_land_rocks_02) | Rob Tuytel, Rico Cilliers | 1 | 1291146 |
| [Coast Land Rocks 03](https://polyhaven.com/a/coast_land_rocks_03) | Rob Tuytel, Rico Cilliers | 1 | 1096655 |
| [Coast Land Rocks 04](https://polyhaven.com/a/coast_land_rocks_04) | Rob Tuytel, Rico Cilliers | 1 | 1086668 |
| [Coast Rocks 01](https://polyhaven.com/a/coast_rocks_01) | Rob Tuytel, Rico Cilliers | 1 | 679936 |
| [Coast Rocks 02](https://polyhaven.com/a/coast_rocks_02) | Rob Tuytel, Rico Cilliers | 1 | 1260423 |
| [Coast Rocks 03](https://polyhaven.com/a/coast_rocks_03) | Rob Tuytel, Rico Cilliers | 1 | 813464 |
| [Coast Rocks 05](https://polyhaven.com/a/coast_rocks_05) | Rob Tuytel | 1 | 771724 |
| [Coastal Cliff 01](https://polyhaven.com/a/coastal_cliff_01) | Rob Tuytel, Rico Cilliers | 1 | 461824 |
| [Coastal Cliff 02](https://polyhaven.com/a/coastal_cliff_02) | Rob Tuytel | 1 | 943284 |
| [Coastal Cliff 04](https://polyhaven.com/a/coastal_cliff_04) | Rob Tuytel, Rico Cilliers | 1 | 1537926 |
| [Crystalline Iceplant](https://polyhaven.com/a/crystalline_iceplant) | James Ray Cock, Jenelle van Heerden | 8 | 13094 |
| [Dandelion 01](https://polyhaven.com/a/dandelion_01) | Rob Tuytel, Rico Cilliers | 5 | 54764 |
| [Dead Quiver Branch 01](https://polyhaven.com/a/dead_quiver_branch_01) | Greg Zaal, Jenelle van Heerden | 1 | 14834 |
| [Dead Quiver Branch 02](https://polyhaven.com/a/dead_quiver_branch_02) | Greg Zaal, Jenelle van Heerden | 1 | 14386 |
| [Dead Quiver Trunk](https://polyhaven.com/a/dead_quiver_trunk) | James Ray Cock, Dario Barresi, Rico Cilliers | 1 | 17978 |
| [Dead Tree Trunk](https://polyhaven.com/a/dead_tree_trunk) | Rob Tuytel | 1 | 101802 |
| [Dead Tree Trunk 02](https://polyhaven.com/a/dead_tree_trunk_02) | Jenelle van Heerden, Rico Cilliers | 1 | 83128 |
| [Didelta Spinosa](https://polyhaven.com/a/didelta_spinosa) | Jenelle van Heerden | 3 | 417187 |
| [Dry Branches Medium 01](https://polyhaven.com/a/dry_branches_medium_01) | Rico Cilliers | 3 | 16803 |
| [Dry Quiver Leaf](https://polyhaven.com/a/dry_quiver_leaf) | Greg Zaal, Rico Cilliers | 2 | 78720 |
| [Fern 02](https://polyhaven.com/a/fern_02) | Rob Tuytel, Rico Cilliers | 4 | 6232 |
| [Fir Sapling](https://polyhaven.com/a/fir_sapling) | Rob Tuytel, Rico Cilliers | 3 | 433021 |
| [Fir Sapling Medium](https://polyhaven.com/a/fir_sapling_medium) | Rob Tuytel, Rico Cilliers | 3 | 1533513 |
| [Flower Empodium](https://polyhaven.com/a/flower_empodium) | Jenelle van Heerden, Rico Cilliers | 5 | 3053 |
| [Flower Gazania](https://polyhaven.com/a/flower_gazania) | James Ray Cock, Jenelle van Heerden | 8 | 14340 |
| [Flower Heliophila](https://polyhaven.com/a/flower_heliophila) | Jenelle van Heerden | 3 | 101621 |
| [Flower Stinkkruid](https://polyhaven.com/a/flower_stinkkruid) | Jenelle van Heerden, Rico Cilliers | 4 | 80716 |
| [Flower Ursinia](https://polyhaven.com/a/flower_ursinia) | Jenelle van Heerden, Rico Cilliers | 5 | 24933 |
| [Grass Bermuda 01](https://polyhaven.com/a/grass_bermuda_01) | Rico Cilliers | 21 | 941 |
| [Grass Medium 01](https://polyhaven.com/a/grass_medium_01) | Rob Tuytel, Rico Cilliers | 17 | 24730 |
| [Grass Medium 02](https://polyhaven.com/a/grass_medium_02) | Rico Cilliers | 5 | 7842 |
| [Island Tree 01](https://polyhaven.com/a/island_tree_01) | Rob Tuytel, Rico Cilliers | 1 | 1599403 |
| [Island Tree 02](https://polyhaven.com/a/island_tree_02) | Rob Tuytel, Rico Cilliers | 1 | 1072213 |
| [Island Tree 03](https://polyhaven.com/a/island_tree_03) | Rob Tuytel, Rico Cilliers | 1 | 2085320 |
| [Jacaranda Tree](https://polyhaven.com/a/jacaranda_tree) | Rob Tuytel, Rico Cilliers | 1 | 3863832 |
| [Lambis Shell](https://polyhaven.com/a/lambis_shell) | Kuutti Siitonen | 1 | 12498 |
| [Leipoldtia Schultzei](https://polyhaven.com/a/leipoldtia_schultzei) | Jenelle van Heerden | 3 | 385504 |
| [Moss 01](https://polyhaven.com/a/moss_01) | Rob Tuytel | 12 | 204 |
| [Namaqualand Boulder 02](https://polyhaven.com/a/namaqualand_boulder_02) | Greg Zaal, Rico Cilliers | 1 | 97964 |
| [Namaqualand Boulder 03](https://polyhaven.com/a/namaqualand_boulder_03) | Jenelle van Heerden, Dario Barresi | 1 | 64826 |
| [Namaqualand Boulder 04](https://polyhaven.com/a/namaqualand_boulder_04) | Jenelle van Heerden | 1 | 59066 |
| [Namaqualand Boulder 05](https://polyhaven.com/a/namaqualand_boulder_05) | Jenelle van Heerden, Dario Barresi | 1 | 89618 |
| [Namaqualand Boulder 06](https://polyhaven.com/a/namaqualand_boulder_06) | Greg Zaal, Jenelle van Heerden | 1 | 109114 |
| [Namaqualand Boulders 01](https://polyhaven.com/a/namaqualand_boulders_01) | Greg Zaal, Jenelle van Heerden | 2 | 40850 |
| [Namaqualand Cliff 01](https://polyhaven.com/a/namaqualand_cliff_01) | Jenelle van Heerden, Rico Cilliers | 1 | 94369 |
| [Namaqualand Cliff 02](https://polyhaven.com/a/namaqualand_cliff_02) | Dario Barresi, Rico Cilliers | 1 | 194080 |
| [Namaqualand Rocks 01](https://polyhaven.com/a/namaqualand_rocks_01) | Greg Zaal, Jenelle van Heerden | 4 | 85716 |
| [Namaqualand Stones 01](https://polyhaven.com/a/namaqualand_stones_01) | Greg Zaal, Jenelle van Heerden | 5 | 70124 |
| [Nettle Plant](https://polyhaven.com/a/nettle_plant) | Rob Tuytel, Rico Cilliers | 6 | 31304 |
| [Othonna Cerarioides](https://polyhaven.com/a/othonna_cerarioides) | James Ray Cock, Jenelle van Heerden | 7 | 118149 |
| [Periwinkle Plant](https://polyhaven.com/a/periwinkle_plant) | Amal Kumar | 6 | 34350 |
| [Pine Roots](https://polyhaven.com/a/pine_roots) | Rob Tuytel | 2 | 162693 |
| [Pine Sapling Small](https://polyhaven.com/a/pine_sapling_small) | Rob Tuytel, Rico Cilliers | 3 | 398144 |
| [Quiver Tree 01](https://polyhaven.com/a/quiver_tree_01) | James Ray Cock, Dario Barresi, Rico Cilliers | 1 | 150124 |
| [Quiver Tree 02](https://polyhaven.com/a/quiver_tree_02) | Dario Barresi, Rico Cilliers | 1 | 82074 |
| [Rock 07](https://polyhaven.com/a/rock_07) | Jenelle van Heerden | 1 | 14844 |
| [Rock 09](https://polyhaven.com/a/rock_09) | Jenelle van Heerden | 1 | 12416 |
| [Rock Face 01](https://polyhaven.com/a/rock_face_01) | Dario Barresi | 1 | 20174 |
| [Rock Face 02](https://polyhaven.com/a/rock_face_02) | Dario Barresi, Rico Cilliers | 1 | 29566 |
| [Rock Moss Set 01](https://polyhaven.com/a/rock_moss_set_01) | Kless Gyzen | 6 | 63127 |
| [Rock Moss Set 02](https://polyhaven.com/a/rock_moss_set_02) | Kless Gyzen | 7 | 57647 |
| [Root Cluster 01](https://polyhaven.com/a/root_cluster_01) | Jenelle van Heerden, Rico Cilliers | 1 | 225261 |
| [Root Cluster 02](https://polyhaven.com/a/root_cluster_02) | Jenelle van Heerden | 8 | 339641 |
| [Sand Rocks Small 01](https://polyhaven.com/a/sand_rocks_small_01) | Rob Tuytel, Rico Cilliers | 1 | 739469 |
| [Searsia Burchellii](https://polyhaven.com/a/searsia_burchellii) | James Ray Cock, Jenelle van Heerden | 3 | 616336 |
| [Searsia Lucida](https://polyhaven.com/a/searsia_lucida) | James Ray Cock, Jenelle van Heerden | 7 | 377192 |
| [Shrub 01](https://polyhaven.com/a/shrub_01) | Rico Cilliers | 1 | 156012 |
| [Shrub 02](https://polyhaven.com/a/shrub_02) | Rico Cilliers | 4 | 27254 |
| [Shrub 03](https://polyhaven.com/a/shrub_03) | Rico Cilliers | 4 | 8287 |
| [Shrub 04](https://polyhaven.com/a/shrub_04) | Rico Cilliers | 1 | 27327 |
| [Shrub Sorrel 01](https://polyhaven.com/a/shrub_sorrel_01) | Rico Cilliers | 11 | 3319 |
| [Single Root](https://polyhaven.com/a/single_root) | Jenelle van Heerden | 1 | 61027 |
| [Stone 01](https://polyhaven.com/a/stone_01) | Dario Barresi, Rico Cilliers | 1 | 53520 |
| [Tree Small 02](https://polyhaven.com/a/tree_small_02) | Rico Cilliers | 1 | 2062487 |
| [Tree Stump 01](https://polyhaven.com/a/tree_stump_01) | Rob Tuytel | 1 | 41046 |
| [Tree Stump 02](https://polyhaven.com/a/tree_stump_02) | Rob Tuytel | 1 | 62345 |
| [Weed Plant 02](https://polyhaven.com/a/weed_plant_02) | Rob Tuytel, Rico Cilliers | 5 | 11116 |
| [Wild Rooibos Bush](https://polyhaven.com/a/wild_rooibos_bush) | James Ray Cock, Jenelle van Heerden | 5 | 27519 |
| **Всего 82** | | **270** | **29 276 091** |

### Породы и форма камня

После `cd3c73f` валуны и гальку во всех биомах Wilds строит `wild/boulder.rs`. Фрагменты скал из старого комплекта больше не выбираются для них. Это сохраняет совместимость с ранее упакованными файлами. Используются карты цвета, рельефа, нормалей, затенения и шероховатости породы в локальных координатах объекта. Проверяйте размер загруженных карт по журналу сборки. [Примеры с ограничением до 1K](devlog/12-stones.md).
