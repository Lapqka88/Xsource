# Requires PowerShell 7 and curl.exe. Run from any directory in the checkout.
[CmdletBinding()]
param(
    [string] $Cache = ".local/polyhaven-world",
    [string] $Out = ".local/Wilds/materials/world.xmat",
    [switch] $Habitats,
    [switch] $Field,
    [switch] $FieldOnly,
    [switch] $VerifyOnly,
    [switch] $Offline
)
$ErrorActionPreference = 'Stop'
Push-Location (Split-Path -Parent $PSScriptRoot)
try {
    if ($FieldOnly -and $Habitats) { throw 'Для биомов укажите -Field вместо -FieldOnly.' }
    if ($FieldOnly) { $Field = $true }
    if (!$FieldOnly -and !$VerifyOnly -and (Test-Path -LiteralPath $Out)) {
        throw "Файл уже существует. Укажите другое имя через -Out."
    }
    $library = Join-Path (Split-Path -Parent $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Out)) "habitats.xveg"
    $habitatMaps = Join-Path (Split-Path -Parent $library) "habitats.xmat"
    $fieldMaps = Join-Path (Split-Path -Parent $library) "field.xmat"
    if ($Field -and !$VerifyOnly -and (Test-Path -LiteralPath $fieldMaps)) {
        throw 'В этой папке уже есть field.xmat. Укажите новую папку через -Out.'
    }
    if ($Habitats -and !$VerifyOnly -and ((Test-Path -LiteralPath $library) -or (Test-Path -LiteralPath $habitatMaps))) {
        throw 'В этой папке уже есть библиотека биомов. Укажите новую папку через -Out.'
    }
    $sources = @()
    if (!$FieldOnly) {
        $sources += Get-Content -LiteralPath "$PSScriptRoot/world-materials.sha256"
    }
    if ($Field) {
        $sources += Get-Content -LiteralPath "$PSScriptRoot/field-materials.sha256"
    }
    if ($Habitats) {
        $sources += Get-Content -LiteralPath "$PSScriptRoot/world-habitats.sha256"
    }
    $root = New-Item -ItemType Directory -Force -Path $Cache
    $agent = 'Xsource/0.1 (https://github.com/Lapqka88/Xsource; offline material import for terrain and forest)'
    $cdn = "https://dl.polyhaven.org/file/ph-assets"
    foreach ($line in $sources) {
        if ($line -cnotmatch '^([a-f0-9]{64})  ((?:Textures|Models)/(?:jpg|gltf)/[48]k/[a-z0-9_]+/([a-z0-9_]+\.(?:jpg|bin|gltf)))$') {
            throw "Неверная запись в списке ресурсов"
        }
        $checksum, $remote, $file = $Matches[1], $Matches[2], $Matches[3]
        $path = Join-Path $root $file
        if (!(Test-Path -LiteralPath $path -PathType Leaf)) {
            if ($Offline -or $VerifyOnly) { throw "Нет карты $file в локальном кэше" }
            $tmp = Join-Path $root ("$file." + [guid]::NewGuid().ToString('N') + ".tmp")
            Write-Output "Poly Haven · $file"
            & curl.exe -A $agent --proto '=https' --location --fail --silent --show-error --retry 2 --max-time 180 "$cdn/$remote" --output $tmp
            if ($LASTEXITCODE -ne 0) { throw "Не удалось получить $file" }
            if ((Get-FileHash -LiteralPath $tmp -Algorithm SHA256).Hash -ne $checksum) {
                throw "Содержимое $file отличается от проверенного"
            }
            Move-Item -LiteralPath $tmp -Destination $path
        } elseif ((Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash -ne $checksum) {
            throw "В кэше другая версия $file. Выберите новый каталог через -Cache."
        }
    }
    if ($VerifyOnly) {
        Write-Output ("Проверены все файлы, " + $sources.Count)
        return
    }
    if (!$FieldOnly) {
        & cargo run --release --locked -p xsource-renderer --example pack_beach -- $root.FullName $Out --world
        if ($LASTEXITCODE -ne 0) { throw "Не удалось собрать материалы" }
    }
    if ($Field) {
        & cargo run --release --locked -p xsource-renderer --example pack_beach -- $root.FullName $fieldMaps --field
        if ($LASTEXITCODE -ne 0) { throw "Не удалось собрать дополнительные поверхности" }
        if ($FieldOnly) {
            Write-Output "Для запуска задайте XSOURCE_FIELD_PACK=$fieldMaps"
            return
        }
    }
    if ($Habitats) {
        & cargo run --release --locked -p xsource-renderer --example pack_beach -- $root.FullName $habitatMaps --habitats
        if ($LASTEXITCODE -ne 0) { throw "Не удалось собрать карты биомов" }
        & cargo run --release --locked -p xsource-renderer --example pack_habitats -- $root.FullName $library
        if ($LASTEXITCODE -ne 0) { throw "Не удалось собрать геометрию биомов" }
    }
    $plantRoot=New-Item -ItemType Directory -Force -Path (Join-Path (Split-Path -Parent (Resolve-Path -LiteralPath $Out)) 'plants')
    foreach ($line in Get-Content -LiteralPath "$PSScriptRoot/world-materials.sha256") {
        if ($line -cmatch '^([a-f0-9]{64})  Models/gltf/[48]k/[a-z0-9_]+/([a-z0-9_]+\.(?:bin|gltf))$') {
            Copy-Item -LiteralPath (Join-Path $root $Matches[2]) -Destination $plantRoot.FullName
        }
    }
    Write-Output "Для запуска задайте XSOURCE_WORLD_PACK=$((Resolve-Path -LiteralPath $Out).Path)"
} finally {
    Pop-Location
}
