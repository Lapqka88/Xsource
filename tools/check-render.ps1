#Requires -Version 7.0
<#
.SYNOPSIS
Сохраняет кадры локальных BSP для проверки загрузки на GPU.
.EXAMPLE
./tools/check-render.ps1 -Maps 'C:\Games\Half-Life 2\hl2\maps' -RayTracing
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Maps,
    [string]$Filter = '*.bsp',
    [ValidateRange(64, 8192)][int]$Width = 960,
    [ValidateRange(64, 8192)][int]$Height = 540,
    [switch]$RayTracing
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$files = @(Get-ChildItem -LiteralPath $Maps -File -Filter '*.bsp' |
    Where-Object Name -Like $Filter | Sort-Object Name)
if (!$files.Count) { throw 'Файлы BSP не найдены. Проверьте путь и фильтр.' }

$manifest = Join-Path $root 'Cargo.toml'
$meta = cargo metadata --manifest-path $manifest --no-deps --format-version 1 --locked
if ($LASTEXITCODE) { throw 'Не удалось определить каталог сборки Cargo.' }
$target = ($meta | ConvertFrom-Json).target_directory
$exe = Join-Path $target ('release/xsource' + $(if ($IsWindows) { '.exe' }))
if (!(Test-Path -LiteralPath $exe -PathType Leaf)) {
    throw 'Соберите Studio командой cargo build --release --locked -p xsource-studio'
}

$mode = if ($RayTracing) { 'rt' } else { 'raster' }
$folder = Join-Path $root ".local/render-$mode-$(Get-Date -Format 'yyyyMMdd-HHmmss-fff')"
New-Item -ItemType Directory -Path $folder | Out-Null
Write-Host "Каталог проверки — $folder"
$flags = @('--upscale', 'native', '--size', "${Width}x${Height}")
if ($RayTracing) { $flags = @('--rtx') + $flags }
$report = foreach ($file in $files) {
    $base = Join-Path $folder $file.BaseName
    $status = 'empty'
    $rt = $false
    $bytes = 0
    if ($file.Length) {
        & $exe $file.FullName @flags --render "$base.png" *> "$base.log"
        $code = $LASTEXITCODE
        $rt = Select-String -LiteralPath "$base.log" -SimpleMatch 'RTX Ray Query: ON' -Quiet
        if (Test-Path -LiteralPath "$base.png" -PathType Leaf) {
            $bytes = (Get-Item -LiteralPath "$base.png").Length
        }
        $status = if ($code -or !$bytes) { 'error' }
                  elseif ($RayTracing -and !$rt) { 'fallback' }
                  else { 'ok' }
    }
    Write-Host "$status $($file.Name)"
    [pscustomobject]@{ Map = $file.Name; Status = $status; RayQuery = $rt; Bytes = $bytes }
}
$report | Export-Csv -LiteralPath (Join-Path $folder 'report.csv') -Encoding utf8
$report | Group-Object Status | Select-Object Name, Count | Format-Table
if (!($report | Where-Object Status -EQ 'ok') -or
    ($report | Where-Object Status -In @('error', 'fallback'))) {
    throw 'Проверка не завершилась в запрошенном режиме. См. report.csv и журналы карт.'
}
