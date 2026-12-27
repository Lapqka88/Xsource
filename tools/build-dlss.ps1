# Windows x64, NVIDIA DLSS 310.9.1. SDK files stay outside version control.
[CmdletBinding()]
param(
    [string]$Dlss = $env:DLSS_SDK,
    [string]$Vulkan = $env:VULKAN_SDK,
    [string]$LibClang = $env:LIBCLANG_PATH,
    [string]$CrtLib,
    [string]$UmLib,
    [string]$UcrtLib = $UmLib,
    [switch]$Offline
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
function Resolve-LocalDirectory([string]$Path, [string]$Name) {
    if (!$Path -or !(Test-Path -LiteralPath $Path -PathType Container)) {
        throw "Укажите каталог $Name."
    }
    return (Resolve-Path -LiteralPath $Path).Path
}
function Confirm-LocalLibrary([string]$Path, [string]$Hash) {
    if ((Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash -ne $Hash) {
        throw "Файл $Path отличается от библиотеки NVIDIA 310.9.1."
    }
}
function Copy-MissingLibrary([string]$Source, [string]$Destination) {
    if (Test-Path -LiteralPath $Destination) {
        if ((Get-FileHash -LiteralPath $Destination).Hash -ne (Get-FileHash -LiteralPath $Source).Hash) {
            throw "В $Destination уже есть другая версия. Выберите отдельный CARGO_TARGET_DIR."
        }
    } else {
        Copy-Item -LiteralPath $Source -Destination $Destination
    }
}
Push-Location -LiteralPath $root
try {
    $hostLine = rustc -vV | Where-Object { $_ -match '^host: ' }
    $platform = $hostLine -replace '^host: ', ''
    if ($platform -notin 'x86_64-pc-windows-gnu','x86_64-pc-windows-msvc') {
        throw "Для $platform используйте стандартную сборку cargo без dlss."
    }
    $sdk = Resolve-LocalDirectory $Dlss 'DLSS_SDK'
    $env:DLSS_SDK = $sdk
    $env:VULKAN_SDK = Resolve-LocalDirectory $Vulkan 'VULKAN_SDK'
    if ($LibClang) { $env:LIBCLANG_PATH = Resolve-LocalDirectory $LibClang 'LIBCLANG_PATH' }
    $metadata = cargo metadata --format-version 1 --no-deps --locked | ConvertFrom-Json
    if ($LASTEXITCODE -or !$metadata.target_directory) { throw 'cargo metadata' }
    $target = $metadata.target_directory
    $release = Join-Path $target 'release'
    $nv = Join-Path $sdk 'lib\Windows_x86_64'
    $dll = Join-Path $nv 'rel\nvngx_dlss.dll'
    Confirm-LocalLibrary $dll '3975567B8943C53ACCE397F2B72380092F84F162D00B0D2C7D08A1025C563983'
    $bridge = Join-Path $target 'xsource-ngx-310.9.1'
    [void][IO.Directory]::CreateDirectory($bridge)
    if ($platform.EndsWith('-gnu')) {
        $crt = Resolve-LocalDirectory $CrtLib 'Microsoft VC x64'
        $um = Resolve-LocalDirectory $UmLib 'Windows SDK um/x64'
        $ucrt = Resolve-LocalDirectory $UcrtLib 'Windows SDK ucrt/x64'
        $lib = Join-Path $nv 'x64\nvsdk_ngx_s.lib'
        Confirm-LocalLibrary $lib '4E5D355086D2BC11E1A0842457D2519EA528EE1F3E112C45679A84960C07DFF3'
        # Build a C ABI boundary. Never ask GNU ld to link the static MSVC CRT.
        $lld = "$(rustc --print sysroot)\lib\rustlib\$platform\bin\rust-lld.exe"
        $exports = nm --defined-only $lib 2>$null | ForEach-Object {
            if ($_ -cmatch '^\w+ T (NVSDK_NGX_(VULKAN|Parameter|UpdateFeature|PopulateParameters|D3D11|D3D12)\w*)$') { $Matches[1] }
        } | Sort-Object -Unique
        if ($exports.Count -lt 12) { throw 'Не удалось прочитать символы NGX.' }
        $def = Join-Path $bridge 'ngx.def'
        Set-Content -LiteralPath $def -Value (@('LIBRARY Xsource_NGX.dll','EXPORTS') + $exports) -Encoding ascii
        $linked = Join-Path $bridge 'Xsource_NGX.dll'
        & $lld -flavor link /dll /timestamp:0 /nodefaultlib:oldnames.lib /machine:x64 "/def:$def" "/out:$linked" "/libpath:$crt" "/libpath:$um" "/libpath:$ucrt" $lib libcmt.lib libcpmt.lib libvcruntime.lib libucrt.lib kernel32.lib advapi32.lib user32.lib shlwapi.lib shell32.lib ole32.lib
        if ($LASTEXITCODE) { throw 'Не удалось связать NGX с библиотеками Microsoft.' }
        # The wrapper expects an SDK layout. Do not write to the supplied SDK.
        $out = Join-Path $bridge 'lib\Windows_x86_64\x64'
        [void][IO.Directory]::CreateDirectory($out)
        [void][IO.Directory]::CreateDirectory("$bridge\include")
        Get-ChildItem -LiteralPath "$sdk\include" -Filter '*.h' -File | ForEach-Object {
            Copy-MissingLibrary $_.FullName (Join-Path "$bridge\include" $_.Name)
        }
        & dlltool -m i386:x86-64 -d $def -l "$out\libnvsdk_ngx_d.a"
        if ($LASTEXITCODE) { throw 'Не удалось собрать библиотеку импорта NGX.' }
        $env:DLSS_SDK = $bridge
        if (!$env:BINDGEN_EXTRA_CLANG_ARGS) {
            $mingw = Split-Path -Parent (Split-Path -Parent (Get-Command gcc).Source)
            $headers = Resolve-LocalDirectory "$mingw\x86_64-w64-mingw32\include" 'MinGW-w64'
            $internal = Resolve-LocalDirectory (gcc -print-file-name=include) 'GCC'
            $env:BINDGEN_EXTRA_CLANG_ARGS = ('--target=x86_64-w64-mingw32 -isystem "{0}" -isystem "{1}"' -f $headers,$internal).Replace('\','/')
        }
    }
    $opts = @('build','--release','--locked','-p','xsource-studio','-p','xsource-mcp','--features','dlss','--bins')
    if ($Offline) { $opts += '--offline' }
    & cargo @opts
    if ($LASTEXITCODE) { throw 'Ошибка сборки Xsource с DLSS.' }
    if ($platform.EndsWith('-gnu')) { Copy-MissingLibrary $linked "$release\Xsource_NGX.dll" }
    Copy-MissingLibrary $dll "$release\nvngx_dlss.dll"
    $notices = Join-Path $release 'notices'
    [void][IO.Directory]::CreateDirectory($notices)
    Copy-MissingLibrary "$sdk\LICENSE.txt" "$notices\NVIDIA-RTX-SDK.txt"
    $guide = Join-Path $sdk 'doc\DLSS_Programming_Guide_Release.pdf'
    if ((Test-Path -LiteralPath $guide) -and (Get-Command pdftotext -ErrorAction SilentlyContinue)) {
        & pdftotext -enc UTF-8 -layout $guide "$bridge\guide.txt" | Out-Null
        if ($LASTEXITCODE) { throw 'pdftotext' }
        $t = [IO.File]::ReadAllText("$bridge\guide.txt")
        $i = $t.LastIndexOf('9.5 Notices', [StringComparison]::Ordinal)
        if ($i -lt 0 -or !$t.Substring($i).Contains('9.6.8 Vulkan-Headers')) { throw 'Проверьте разделы 9.5 и 9.6 руководства DLSS.' }
        [IO.File]::WriteAllText("$notices\NVIDIA-DLSS.txt", $t.Substring($i))
    } else {
        Write-Warning 'Для комплекта с уведомлениями нужны pdftotext и руководство DLSS из каталога SDK.'
    }
    Write-Output $release
} finally {
    Pop-Location
}
