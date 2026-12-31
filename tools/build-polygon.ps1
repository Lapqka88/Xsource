#Requires -Version 7.0
# Offline builder for a standalone Windows walk. Never reads an installed game.
[CmdletBinding()]
param(
    [string] $OutDir = '.local/Polygon',
    [string] $Surfaces = '.local/polygon-pbr',
    [string] $Forest = '.local/sim-pbr-wood',
    [switch] $Dlss,
    [switch] $PackageOnly
)
$ErrorActionPreference = 'Stop'
Push-Location (Split-Path -Parent $PSScriptRoot)
try {
    $metadata = cargo metadata --format-version 1 --no-deps --locked | ConvertFrom-Json
    if ($LASTEXITCODE) { throw 'Не удалось определить каталог сборки' }
    $release = Join-Path $metadata.target_directory 'release'
    $project = [IO.Path]::GetFullPath($OutDir, (Get-Location).Path)
    $scene = Join-Path $project 'levels/sector.xscene'
    $bank = Join-Path $project 'levels/sector.xhd'
    if (!$PackageOnly) {
        if ((Test-Path -LiteralPath $project) -and (Get-ChildItem -LiteralPath $project -Force)) {
            throw 'Укажите пустой каталог через -OutDir. Изменённый уровень нужно сохранить отдельно.'
        }
        & "$PSScriptRoot/fetch-polygon.ps1" -Surfaces $Surfaces -Forest $Forest
        $build = @('build','--release','--locked','--offline')
        & cargo @build -p xsource-renderer --example pack_beach --example polygon
        if ($LASTEXITCODE) { throw 'Не удалось собрать конвертеры' }
        $bins = @('-p','xsource-studio','--bin','xsource','--bin','xsource-player')
        if ($Dlss) { $bins += @('--features','dlss') }
        & cargo @build @bins
        if ($LASTEXITCODE) { throw 'Не удалось собрать Player и Studio' }
        & "$PSScriptRoot/polygon-sign.ps1" -Output (Join-Path (Resolve-Path $Surfaces).Path 'sign.png')
        & "$release/examples/pack_beach.exe" --polygon $Surfaces $Forest $bank
        if ($LASTEXITCODE) { throw 'Ошибка упаковки XHD' }
        & "$release/examples/polygon.exe" $project $Surfaces $Forest
        if ($LASTEXITCODE) { throw 'Ошибка построения полигона' }
    }
    if (!(Test-Path -LiteralPath $scene) -or !(Test-Path -LiteralPath $bank)) { throw 'Уровень не собран' }
    & "$release/examples/polygon.exe" --check $project
    if ($LASTEXITCODE) { throw 'Не удалось пройти проверочный маршрут' }
    if (!(Test-Path -LiteralPath "$project/.gitignore")) {
        Set-Content -LiteralPath "$project/.gitignore" -Encoding ascii -Value '*'
    }
    Copy-Item -LiteralPath "$release/xsource.exe","$release/xsource-player.exe" -Destination $project
    $notices = New-Item -ItemType Directory -Force -Path "$project/notices"
    Copy-Item -LiteralPath 'LICENSE' -Destination "$notices/Xsource.txt"
    if ($Dlss) {
        Copy-Item -LiteralPath "$release/nvngx_dlss.dll" -Destination $project
        if (Test-Path -LiteralPath "$release/Xsource_NGX.dll") {
            Copy-Item -LiteralPath "$release/Xsource_NGX.dll" -Destination $project
        }
        Copy-Item -LiteralPath "$release/notices/NVIDIA-RTX-SDK.txt","$release/notices/NVIDIA-DLSS.txt" -Destination $notices
    }
    $quality = if ($Dlss) {'dlss'} else {'native'}
    $ultra = if ($Dlss) {'dlaa'} else {'native'}
    $profiles = @{
        Play = "--size 1672x940 --path-tracing --upscale $quality"
        Ray = "--size 1672x940 --rtx --upscale $quality"
        Ultra = "--size 1920x1080 --path-tracing --upscale $ultra"
        Fast = "--size 1672x940 --upscale fsr"
    }
    $header = @('@echo off','setlocal','cd /d "%~dp0"')
    foreach ($item in $profiles.GetEnumerator()) {
        $command = 'start "" "%~dp0xsource-player.exe" "%~dp0xproject.json" --defaults --no-hud --uncapped ' + $item.Value
        Set-Content -LiteralPath "$project/$($item.Key).cmd" -Encoding ascii -Value ($header + $command)
    }
    Set-Content -LiteralPath "$project/Studio.cmd" -Encoding ascii -Value ($header + 'start "" "%~dp0xsource.exe" "%~dp0levels\sector.xscene" --rtx')
    @"
Полигон • Пост 17
Отдельная прогулка на Xsource

Play.cmd    1672×940, трассировка путей, $quality
Ray.cmd     1672×940, лучевые тени, отражения и непрямой свет, $quality
Ultra.cmd   1920×1080, трассировка путей, $ultra
Fast.cmd    1672×940, FSR Quality без трассировки
Studio.cmd  Редактирование уровня

WASD — движение, мышь — обзор, Shift — бег, пробел — прыжок.
Esc — пауза и настройки. Для захвата мыши щёлкните в окне.
Пройдите между створками. Слева станция с антенной. В неё можно зайти.
Справа караульная и вышка. Спускайтесь по дороге и идите прямо по грунту до края воронки.
Подъёма на вышку и на второй этаж нет. Статические лужи отражают небо и окружение.
Для переноса скопируйте всю папку, включая levels\sector.xhd, библиотеки и notices.
Исходные материалы Poly Haven, CC0. Адреса и состав приведены в notices\Материалы.txt.
"@ | Set-Content -LiteralPath "$project/Прочти меня.txt" -Encoding utf8BOM
    $ids = @('overcast_soil_puresky','asphalt_02','cracked_concrete_wall','rusty_metal_sheet',
        'pine_bark','fir_tree_01','pine_tree_01','shrub_03','moss_01','mud_forest','grass_medium_01','nettle_plant','weed_plant_02',
        'forest_ground_04','rock_surface','dry_river_pebbles','grass_path_3')
    $ids | ForEach-Object { "https://polyhaven.com/a/$_" } | Set-Content -LiteralPath "$notices/Материалы.txt" -Encoding utf8BOM
    Write-Output $project
} finally {
    Pop-Location
}
