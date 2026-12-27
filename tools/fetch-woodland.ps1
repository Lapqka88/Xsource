# Requires PowerShell 7. Supplemental CC0 scans for the temperate valley.
[CmdletBinding()]
param(
    [string] $Cache = ".local/polyhaven-world",
    [string] $AtlasCache = ".local/ambientcg-plants",
    [string] $OutDir = ".local/Wilds/materials",
    [switch] $CanopyOnly,
    [switch] $Offline,
    [switch] $PrepareOnly,
    [switch] $VerifyOnly
)
$ErrorActionPreference = 'Stop'
Push-Location (Split-Path -Parent $PSScriptRoot)
try {
    $out = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutDir)
    $ground = Join-Path $out 'upland.xmat'
    $green = Join-Path $out 'flora.xmat'
    $canopy = Join-Path $out 'canopy.xmat'
    $baseExists = (Test-Path -LiteralPath $ground) -or (Test-Path -LiteralPath $green)
    if (!$VerifyOnly -and !$PrepareOnly -and ((Test-Path -LiteralPath $canopy) -or (!$CanopyOnly -and $baseExists))) {
        throw 'В этой папке уже есть новый комплект. Укажите пустой каталог через -OutDir.'
    }
    $ph = New-Item -ItemType Directory -Force -Path $Cache
    $acg = New-Item -ItemType Directory -Force -Path $AtlasCache
    $agent = 'Xsource/0.1 (https://github.com/Lapqka88/Xsource; offline material import for terrain and forest)'
    $sources = Get-Content -LiteralPath "$PSScriptRoot/woodland.sha256"
    if ($CanopyOnly) {
        $sources = @($sources | Where-Object { $_ -match '\.zip$' })
        if ($sources.Count -ne 13) { throw 'Проверьте список архивов листвы' }
    }
    foreach ($line in $sources) {
        if ($line -cmatch '^([a-f0-9]{64})  (Textures/jpg/4k/[a-z_0-9]+/([a-z0-9_]+\.jpg))$') {
            $checksum, $remote, $file = $Matches[1], $Matches[2], $Matches[3]
            $url = "https://dl.polyhaven.org/file/ph-assets/$remote"
            $root = $ph
            $atlas = $false
        } elseif ($line -cmatch '^([a-f0-9]{64})  ((?:LeafSet|Foliage)\d{3}_4K-JPG)\.zip$') {
            $checksum, $id = $Matches[1], $Matches[2]
            $file = "$id.zip"
            $url = "https://ambientcg.com/get?file=$file"
            $root = $acg
            $atlas = $true
        } else {
            throw 'Неверный формат списка ресурсов'
        }
        $path = Join-Path $root $file
        if (!(Test-Path -LiteralPath $path -PathType Leaf)) {
            if ($Offline -or $VerifyOnly) { throw "Нет файла $file в локальном кэше" }
            $tmp = Join-Path $root ("$file." + [guid]::NewGuid().ToString('N') + ".tmp")
            Write-Output "CC0 · $file"
            & curl.exe -A $agent --proto '=https' --location --fail --silent --show-error --retry 2 --max-time 180 $url --output $tmp
            if ($LASTEXITCODE -ne 0) { throw "Не удалось получить $file" }
            if ((Get-FileHash -LiteralPath $tmp -Algorithm SHA256).Hash -ne $checksum) {
                throw "Содержимое $file отличается от проверенного"
            }
            Move-Item -LiteralPath $tmp -Destination $path
        } elseif ((Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash -ne $checksum) {
            throw "В кэше другая версия $file. Выберите новый каталог для кэша."
        }
        if ($atlas -and !$VerifyOnly) {
            # Never unpack an archive wholesale. Only exact, bounded image
            # entries are copied, with locally chosen destination names.
            $zip = [IO.Compression.ZipFile]::OpenRead($path)
            try {
                foreach ($name in 'Color','NormalGL','Opacity','Roughness') {
                    $leaf = "${id}_$name.jpg"
                    $entry = $zip.GetEntry($leaf)
                    if ($null -eq $entry -or $entry.Length -gt 64MB -or $entry.Length -eq 0) {
                        throw "Неверная карта $leaf"
                    }
                    $dest = Join-Path $root $leaf
                    if (Test-Path -LiteralPath $dest) {
                        $inputStream = $entry.Open()
                        try {
                            $hash = [Convert]::ToHexString([System.Security.Cryptography.SHA256]::HashData($inputStream))
                        } finally { $inputStream.Dispose() }
                        if ((Get-FileHash -LiteralPath $dest -Algorithm SHA256).Hash -ne $hash) {
                            throw "В кэше другая карта $leaf. Укажите чистый каталог через -AtlasCache."
                        }
                    } else {
                        [IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $dest, $false)
                    }
                }
            } finally { $zip.Dispose() }
        }
    }
    Write-Output ("Проверены все файлы, " + $sources.Count)
    if ($VerifyOnly -or $PrepareOnly) { return }
    if (!$CanopyOnly) {
        & cargo run --release --locked -p xsource-renderer --example pack_beach -- $ph.FullName $ground --upland
        if ($LASTEXITCODE -ne 0) { throw "Не удалось собрать грунт долины" }
        & cargo run --release --locked -p xsource-renderer --example pack_beach -- $acg.FullName $green --flora
        if ($LASTEXITCODE -ne 0) { throw "Не удалось собрать листву" }
    }
    & cargo run --release --locked -p xsource-renderer --example pack_beach -- $acg.FullName $canopy --canopy
    if ($LASTEXITCODE -ne 0) { throw "Не удалось собрать листья ближнего плана" }
    Write-Output "Поместите upland.xmat, flora.xmat и canopy.xmat рядом с world.xmat"
} finally {
    Pop-Location
}
