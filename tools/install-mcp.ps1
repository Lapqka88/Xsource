#requires -Version 7.0
# Register this checkout only. Never change the user's global Codex settings.
[CmdletBinding()]
param(
    [string] $RuntimeDir,
    [ValidateSet('1k','2k','4k')]
    [string] $Textures = '2k',
    [switch] $PrintOnly
)
$ErrorActionPreference = 'Stop'
Push-Location (Split-Path -Parent $PSScriptRoot)
try {
    $root = (Get-Item -LiteralPath '.').FullName
    if (!$RuntimeDir) {
        $meta = & cargo metadata --format-version 1 --no-deps --locked | ConvertFrom-Json
        if ($LASTEXITCODE -ne 0 -or !$meta.target_directory) { throw 'Ошибка cargo metadata' }
        $RuntimeDir = Join-Path $meta.target_directory 'release'
    }
    $name = if ($IsWindows) { 'xsource-mcp.exe' } else { 'xsource-mcp' }
    $server = Join-Path $RuntimeDir $name
    if (!(Test-Path -LiteralPath $server -PathType Leaf)) {
        throw 'Сначала соберите сервер командой cargo build --release --locked -p xsource-mcp или укажите -RuntimeDir.'
    }
    $exe = (Get-Item -LiteralPath $server).FullName
    $path = Join-Path $root '.codex/config.toml'
    $project = ConvertTo-Json -Compress -InputObject $root
    $lines = @(
        '[mcp_servers.xsource]'
        ('command = ' + (ConvertTo-Json -Compress -InputObject $exe))
        ('args = ["--root", ' + $project + ']')
        ('cwd = ' + $project)
        'startup_timeout_sec = 25'
        'tool_timeout_sec = 180'
        ''
        '[mcp_servers.xsource.env]'
        ('XSOURCE_WORLD_TEXTURES = "' + $Textures + '"')
    )
    foreach ($pack in @(
        @('XSOURCE_WORLD_PACK', '.local/Wilds/materials/world.xmat'),
        @('XSOURCE_BEACH_PACK', '.local/Beach5/materials/beach.xmat')
    )) {
        $asset = Join-Path $root $pack[1]
        if (Test-Path -LiteralPath $asset -PathType Leaf) {
            $lines += $pack[0] + ' = ' + (ConvertTo-Json -Compress -InputObject $asset)
        }
    }
    $block = ($lines -join [Environment]::NewLine) + [Environment]::NewLine
    if ($PrintOnly) {
        Write-Output $block
        return
    }
    if (Test-Path -LiteralPath $path) {
        if ([IO.File]::ReadAllText($path).Contains($block)) {
            Write-Output 'Настройка Xsource уже есть в этом проекте.'
            return
        }
        throw 'В проекте уже есть .codex/config.toml. Используйте -PrintOnly для вывода секции Xsource. Файл оставлен без изменений.'
    }
    $folder = [IO.Directory]::CreateDirectory((Split-Path -Parent $path))
    if ($folder.Attributes -band [IO.FileAttributes]::ReparsePoint) {
        throw 'Папка .codex не должна быть ссылкой.'
    }
    $file = [IO.File]::Open($path, [IO.FileMode]::CreateNew, [IO.FileAccess]::Write, [IO.FileShare]::None)
    try {
        $bytes = [Text.UTF8Encoding]::new($false).GetBytes($block)
        $file.Write($bytes, 0, $bytes.Length)
    } finally { $file.Dispose() }
    Write-Output 'Подключение xsource добавлено в .codex/config.toml этого проекта.'
} finally { Pop-Location }
