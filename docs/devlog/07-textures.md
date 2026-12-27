# 07 · Зёрна песка и прожилки камня

[Дневник](README.md) · [Источники и сборка](../beach-materials.md) · [Измерения](../simulation/benchmarks.md#профили-текстур)

27 декабря 2026 года. Сборка `a0a8929`, карта «Берег • Отлив», камера вблизи мокрого песка. RTX 3080 Vulkan, 1280 × 720, TAAU 100 %, тени и AO. Кадры сняты в Studio без интерфейса. Между снимками менялся только режим материалов.

![Процедурный песок и отдельные тёмные пятна на гальке](images/07-before.png)

На первом кадре у двух камней заметны одинаковые крупные поры. На переднем плане рельеф читается в основном по бликам.

![Та же кромка воды с картами песка и породы](images/07-scans.png)

С подключёнными картами видны мелкие включения в песке и неоднородная порода. По форме вала справа можно проверить, что положение камня и деформация грунта совпадают. Сам вал местами слишком крутой. Отдельно проверяем перераспределение вытесненного песка.

```powershell
$env:XSOURCE_BEACH_PACK = (Resolve-Path .local/Beach5/materials/beach.xmat).Path
foreach ($quality in 'off','8k') {
    $env:XSOURCE_BEACH_TEXTURES = $quality
    cargo run --release --locked --bin xsource -- --coast --size 1280x720 --upscale native --at 3 --sun 32 --camera -95 -93 20 64 42 --render ".local/$quality.png"
}
```

[Материалы](../beach-materials.md) предоставлены [Poly Haven](https://polyhaven.com/) на условиях [CC0](https://polyhaven.com/license). Для сыгранной сцены остаются [ограничения](../simulation/known_issues.md#текстуры-beach5) этого способа детализации.
