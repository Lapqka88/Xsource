#Requires -Version 7.0
# Poly Haven CC0. Default to the user's existing local cache.
[CmdletBinding()]
param(
    [string] $Surfaces = '.local/polygon-pbr',
    [string] $Forest = '.local/sim-pbr-wood',
    [switch] $Download
)
$ErrorActionPreference = 'Stop'
Push-Location (Split-Path -Parent $PSScriptRoot)
try {
    $rows = Get-Content -LiteralPath "$PSScriptRoot/polygon.sha256"
    if ($rows.Count -ne 75) { throw 'Неполный список материалов полигона' }
    foreach ($row in $rows) {
        if ($row -cnotmatch '^([a-f0-9]{64})  ((?:Textures|Models|HDRIs)/(?:jpg|hdr|gltf)/[48]k/(?:[a-z0-9_]+/)?([a-z0-9_]+\.(?:jpg|gltf|bin|hdr)))$') {
            throw 'Недопустимый путь материала'
        }
        $checksum, $relative, $name = $Matches[1], $Matches[2], $Matches[3]
        $dir = if ($name -match '^(asphalt_02|cracked_concrete_wall|rusty_metal_sheet|overcast_soil_puresky)_') { $Surfaces } else { $Forest }
        $file = Join-Path $dir $name
        if (!(Test-Path -LiteralPath $file -PathType Leaf)) {
            if (!$Download) { throw "Нет $name. Для загрузки недостающих материалов укажите -Download." }
            New-Item -ItemType Directory -Force -Path $dir | Out-Null
            $tmp = "$file.$([guid]::NewGuid().ToString('N')).tmp"
            Invoke-WebRequest -Uri "https://dl.polyhaven.org/file/ph-assets/$relative" -OutFile $tmp -MaximumRetryCount 2 -UserAgent 'Xsource offline asset preparation/1.0'
            if ((Get-FileHash -LiteralPath $tmp).Hash -ne $checksum) { throw "Изменился исходник $name" }
            Move-Item -LiteralPath $tmp -Destination $file
        } elseif ((Get-FileHash -LiteralPath $file).Hash -ne $checksum) {
            throw "Локальный файл $name отличается от контрольной суммы. Он сохранён без изменений."
        }
    }
    Write-Output 'Полигон · проверены 75 исходных файлов'
} finally {
    Pop-Location
}
