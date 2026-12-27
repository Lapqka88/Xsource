# Requires PowerShell 7 and curl.exe. Run from any directory in the checkout.
[CmdletBinding()]
param(
    [string] $Cache = ".local/polyhaven-beach",
    [string] $Out = ".local/Beach5/materials/beach.xmat",
    [switch] $Offline
)
$ErrorActionPreference = 'Stop'
Push-Location (Split-Path -Parent $PSScriptRoot)
try {
    if (Test-Path -LiteralPath $Out) {
        throw "Файл уже существует. Укажите другое имя через -Out."
    }
    $root = New-Item -ItemType Directory -Force -Path $Cache
    $agent = 'Xsource/0.1 (https://github.com/Lapqka88/Xsource; offline material import for Beach5)'
    $cdn = "https://dl.polyhaven.org/file/ph-assets/Textures/jpg"
    foreach ($line in Get-Content -LiteralPath "$PSScriptRoot/beach-materials.sha256") {
        if ($line -cnotmatch '^([a-f0-9]{64})  ((sand_03|rock_surface|pine_bark|cotton_jersey)_(diff|arm|nor_gl|disp)_(4k|8k)\.jpg)$') {
            throw "Неверная запись в beach-materials.sha256"
        }
        $checksum, $file, $set, $size = $Matches[1], $Matches[2], $Matches[3], $Matches[5]
        $path = Join-Path $root $file
        if (!(Test-Path -LiteralPath $path -PathType Leaf)) {
            if ($Offline) { throw "Нет карты $file в локальном кэше" }
            $tmp = Join-Path $root ("$file." + [guid]::NewGuid().ToString('N') + ".tmp")
            Write-Output "Poly Haven · $file"
            & curl.exe -A $agent --proto '=https' --location --fail --silent --show-error --retry 2 --max-time 180 "$cdn/$size/$set/$file" --output $tmp
            if ($LASTEXITCODE -ne 0) { throw "Не удалось получить $file" }
            if ((Get-FileHash -LiteralPath $tmp -Algorithm SHA256).Hash -ne $checksum) {
                throw "Содержимое $file отличается от проверенного"
            }
            Move-Item -LiteralPath $tmp -Destination $path
        } elseif ((Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash -ne $checksum) {
            throw "В кэше другая версия $file. Выберите новый каталог через -Cache."
        }
    }
    & cargo run --release --locked -p xsource-renderer --example pack_beach -- $root.FullName $Out
    if ($LASTEXITCODE -ne 0) { throw "Не удалось собрать материалы" }
    Write-Output "Для запуска задайте XSOURCE_BEACH_PACK=$((Resolve-Path -LiteralPath $Out).Path)"
} finally {
    Pop-Location
}
