#requires -Version 7.2
[CmdletBinding()]
param(
    [string]$MakeNsis,
    [string]$OutputRoot,
    [string]$TargetDirectory,
    [string]$ComponentTarget,
    [string]$ArkeExe,
    [string]$ArgusExe
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$desktop = Split-Path -Parent $PSScriptRoot
$root = Split-Path -Parent $desktop
# The 1.0.0 Dock artwork is also the reference for the preview sheet.
# Verify the originals here so an unrelated folder/theme change cannot replace them.
$dockArtwork = [ordered]@{
    'Desktop/assets/MacTahoe/file-manager.svg' = '1dd88e9ee27a257855d8712de3870cf7ca7c87f3e591f45de7444c2456bfa007'
    'MAC-UI/src/static/icons/launchpad.svg' = '925662371797f87210630581717a5c05e8da446495ff5dfb9530eeb2d1f454d9'
    'Desktop/assets/MacTahoe/preferences-system.svg' = '8ff99c6c70c0a33282aa351e3de4f0fc29bb4437d3cfe6c6ae6cfda4a7b97632'
}
foreach ($file in $dockArtwork.Keys) {
    $actual = (Get-FileHash -LiteralPath (Join-Path $root $file) -Algorithm SHA256).Hash
    if ($actual -ne $dockArtwork[$file]) { throw "Dock 图标与 1.0.0 原件不符，停止打包。$file" }
}
if (!$OutputRoot) { $OutputRoot = Join-Path $root '发布' }
if (!$MakeNsis) {
    $found = Get-Command makensis.exe -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($found) { $MakeNsis = $found.Source }
    elseif ($env:LOCALAPPDATA) { $MakeNsis = Join-Path $env:LOCALAPPDATA 'tauri\NSIS-3.13\makensis.exe' }
    if (!$MakeNsis -or !(Test-Path -LiteralPath $MakeNsis -PathType Leaf)) { throw '请用 -MakeNsis 指定 NSIS 的 makensis.exe' }
}
$MakeNsis = (Resolve-Path -LiteralPath $MakeNsis).Path
$version = (Select-String -LiteralPath (Join-Path $root 'Cargo.toml') -Pattern '^version = "([^"]+)"').Matches[0].Groups[1].Value
if ($version -notmatch '^(\d+\.\d+\.\d+)(?:-preview\.(\d+))?$') { throw "不支持的版本格式 $version" }
$winVersion = $Matches[1] + '.' + $(if ($Matches.ContainsKey(2)) { $Matches[2] } else { '0' })
$output = Join-Path ([IO.Path]::GetFullPath($OutputRoot, $PWD.Path)) "v$version"
if (Test-Path -LiteralPath $output) { throw "已存在的版本不能覆盖。$output" }
if (!$TargetDirectory) { $TargetDirectory = Join-Path $desktop 'target' }
$target = [IO.Path]::GetFullPath($TargetDirectory,$PWD.Path)
if (!$ComponentTarget) { $ComponentTarget = Join-Path $target 'components' }
$ComponentTarget = [IO.Path]::GetFullPath($ComponentTarget,$PWD.Path)
$needed = @()
if (!$ArkeExe) {
    $needed += 'Arke'
    $ArkeExe = Join-Path $ComponentTarget 'Arke\release\arke.exe'
}
if (!$ArgusExe) {
    $needed += 'Argus'
    $ArgusExe = Join-Path $ComponentTarget 'Argus\release\argus.exe'
}
if ($needed.Count) {
    & (Join-Path $PSScriptRoot 'Build-Components.ps1') -Component $needed -TargetDirectory $ComponentTarget
}
$ArkeExe = (Resolve-Path -LiteralPath $ArkeExe).ProviderPath
$ArgusExe = (Resolve-Path -LiteralPath $ArgusExe).ProviderPath
$arke = Join-Path $root 'Arke-Tahoe-Glass\Arke'
$argus = Join-Path $root 'Argus'
$arkeVersion = (Select-String -LiteralPath (Join-Path $arke 'Cargo.toml') -Pattern '^version = "([^"]+)"').Matches[0].Groups[1].Value
$argusVersion = (Get-Content -LiteralPath (Join-Path $argus 'resources/app.json') -Raw | ConvertFrom-Json).version
$work = Join-Path $target "release-packaging\$version\$([guid]::NewGuid().ToString('N'))"
$payload = Join-Path $work 'MAC Desktop'
$dist = Join-Path $work 'dist'
New-Item -ItemType Directory -Path $payload,$dist | Out-Null
$stem = "MAC-Desktop-$version-Windows-x64"
$setup = Join-Path $dist "$stem-Setup.exe"
$portable = Join-Path $dist "$stem-Portable.zip"

# Local file!() and panic locations must not disclose the builder's home.
# The encoded form preserves Unicode, whitespace and literal parentheses.
$originalFlags = $env:CARGO_ENCODED_RUSTFLAGS
$flags = @()
if ($originalFlags) { $flags += $originalFlags.Split([char]31) }
elseif ($env:RUSTFLAGS) { $flags += $env:RUSTFLAGS.Split(' ',[StringSplitOptions]::RemoveEmptyEntries) }
$flags += @('-C','target-feature=+crt-static')
$rules = @(
    @($env:USERPROFILE, '/build/home'),
    @($env:CARGO_HOME, '/build/cargo'),
    @($env:RUSTUP_HOME, '/build/rustup'),
    @($root, '/build/mac-desktop'),
    @($target, '/build/desktop-target')
)
foreach ($rule in $rules) {
    $prefix, $alias = $rule
    if ($prefix -and [IO.Path]::IsPathFullyQualified($prefix)) {
        $flags += "--remap-path-prefix=$prefix=$alias"
        $flags += "--remap-path-prefix=$($prefix.Replace('\','/'))=$alias"
    }
}
Push-Location -LiteralPath $root
try {
    $env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]31
    cargo build --locked --profile dist --workspace --target-dir $target
    if ($LASTEXITCODE) { throw '应用构建失败' }
    cargo test --locked --profile dist --workspace --target-dir $target -- --test-threads=1
    if ($LASTEXITCODE) { throw '工作区测试未通过' }
} finally {
    if ($null -eq $originalFlags) { Remove-Item -LiteralPath Env:CARGO_ENCODED_RUSTFLAGS -ErrorAction SilentlyContinue }
    else { $env:CARGO_ENCODED_RUSTFLAGS = $originalFlags }
    Pop-Location
}

function Confirm-X64Image([string]$Path) {
    $file = [IO.BinaryReader]::new([IO.File]::OpenRead($Path))
    try {
        if ($file.ReadUInt16() -ne 0x5a4d) { throw "不是可执行文件 $Path" }
        $file.BaseStream.Position = 0x3c
        $file.BaseStream.Position = $file.ReadUInt32()
        if ($file.ReadUInt32() -ne 0x4550 -or $file.ReadUInt16() -ne 0x8664) {
            throw "必须使用 Windows x64 程序 $Path"
        }
    } finally { $file.Dispose() }
}

$programs = @(
    @('mac-desktop.exe', (Join-Path $target 'dist\mac-desktop.exe'), $version),
    @('arke.exe', $ArkeExe, $arkeVersion),
    @('argus.exe', $ArgusExe, $argusVersion)
)
foreach ($program in $programs) {
    $binary,$exe,$expected = $program
    Confirm-X64Image $exe
    $info = (Get-Item -LiteralPath $exe).VersionInfo
    $actual = $info.ProductVersion
    if (!$actual -or $actual.Split('+')[0] -ne $expected) {
        throw "$binary 版本应为 $expected。实际版本为 $actual"
    }
    # The integrated builds share their upstream version numbers. Reject stale
    # standalone components passed through -ArkeExe or -ArgusExe.
    if ($binary -eq 'arke.exe' -and $info.ProductName -ne 'MAC Desktop Files') {
        throw '请使用本项目构建的 MAC Desktop Files 文件管理器。'
    }
    if ($binary -eq 'argus.exe' -and $actual -ne "$expected+macdesktop.$version") {
        throw "请为 MAC Desktop $version 重新构建 Argus 组件。"
    }
    Copy-Item -LiteralPath $exe -Destination (Join-Path $payload $binary)
}
# Arke's portable marker gives this copy its own pipe and data folder. Do not
# forward requests to a different installation or overwrite its preferences.
[IO.File]::WriteAllText((Join-Path $payload 'portable.txt'), 'MAC Desktop Files')
@('@echo off', 'start "" "%~dp0mac-desktop.exe" --export-logs') |
    Set-Content -LiteralPath (Join-Path $payload '导出诊断日志.cmd') -Encoding ascii
@(
    '@echo off'
    'setlocal DisableDelayedExpansion'
    'if not defined LOCALAPPDATA exit /b 2'
    'set "MAC_DESKTOP_PROFILE=%LOCALAPPDATA%\MAC Desktop\Preview"'
    'start "" "%~dp0mac-desktop.exe" --preview --preserve-explorer --keep-taskbar --launchpad'
) | Set-Content -LiteralPath (Join-Path $payload '预览启动台.cmd') -Encoding ascii
Copy-Item -LiteralPath (Join-Path $root 'docs\guide.md') -Destination (Join-Path $payload '使用说明.md')
# Explicit allowlist. Neither settings nor generated caches belong in the archive.
$resources = @(
    @('MacTahoe', (Join-Path $desktop 'assets\MacTahoe'), @('COPYING','NOTICE.md','file-manager.svg','preferences-system.svg')),
    @('licenses\Arke', $arke, @('LICENSE','NOTICE','TRADEMARK.md','THIRD_PARTY_LICENSES.md','THIRD_PARTY_NOTICES.md')),
    @('licenses\Argus', $argus, @('LICENSE','THIRD-PARTY-NOTICES.txt','SOURCE.md')),
    @('licenses\MAC-UI', (Join-Path $root 'MAC-UI'), @('LICENSE','NOTICE.md')),
    @('licenses\MAC-UI', (Join-Path $root 'MAC-UI\src\static\icons'), @('launchpad.svg')),
    @('licenses\Desktop', $desktop, @('LICENSE'))
)
foreach ($set in $resources) {
    $dest,$src,$files = $set
    $folder = Join-Path $payload $dest
    [void][IO.Directory]::CreateDirectory($folder)
    foreach ($f in $files) { Copy-Item -LiteralPath (Join-Path $src $f) -Destination $folder }
}
Copy-Item -LiteralPath (Join-Path $root 'LICENSE') -Destination (Join-Path $payload 'LICENSE.txt')
foreach ($notice in 'LICENSING.md','UPSTREAM.md') {
    Copy-Item -LiteralPath (Join-Path $root $notice) -Destination $payload
}
$nsisDir = Split-Path -Parent $MakeNsis
$copying = Join-Path $nsisDir 'COPYING'
if (!(Test-Path -LiteralPath $copying -PathType Leaf)) {
    $copying = Join-Path (Split-Path -Parent $nsisDir) 'COPYING'
}
if (!(Test-Path -LiteralPath $copying -PathType Leaf)) { throw '请使用包含 COPYING 文件的 NSIS 完整发行包' }
& (Join-Path $root 'tools\Write-Notices.ps1') -OutputFile (Join-Path $payload 'THIRD-PARTY-NOTICES.txt') -NsisCopying $copying
& (Join-Path $root 'tools\Write-Catalog.ps1') -OutputFile (Join-Path $payload 'Windows设置清单.html')
$body = (ConvertFrom-Markdown -LiteralPath (Join-Path $payload '使用说明.md')).Html
@"
<!doctype html><html lang="zh-CN"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>MAC Desktop · 使用说明</title>
<style>
:root{color-scheme:light dark;--paper:#fff;--ink:#192438;--muted:#53647a;--blue:#005bb7;--line:#dae2ed;--tint:#eff5fc}
@media(prefers-color-scheme:dark){:root{--paper:#131922;--ink:#ebeff6;--muted:#b3c1d5;--blue:#87c1ff;--line:#38475e;--tint:#202c3d}}
body{margin:auto;max-width:850px;padding:48px 6vw 90px;background:var(--paper);color:var(--ink);font:16px/1.85 "Segoe UI","Microsoft YaHei UI",sans-serif}
header{display:flex;flex-wrap:wrap;justify-content:space-between;border-bottom:1px solid var(--line);padding-bottom:18px;color:var(--muted);font-size:14px}
h1{font-size:clamp(27px,4vw,40px);letter-spacing:-.025em;margin:30px 0 0}
h2{margin:2em 0 .4em;padding-top:.8em;border-top:1px solid var(--line)}
a{color:var(--blue);text-underline-offset:4px}
li{margin:.55em 0}ul,ol{padding-left:1.5em}code{font-size:.92em;background:var(--tint);padding:2px 5px;border-radius:5px;overflow-wrap:anywhere}
table{border-collapse:collapse;width:100%;font-size:.94em}td,th{border:1px solid var(--line);padding:8px 12px;text-align:left}th{background:var(--tint)}
</style></head><body><header><span>MAC Desktop · $version · Windows 11 x64</span><a href="Windows设置清单.html">Windows 设置清单</a></header>
<main>$body</main></body></html>
"@ | Set-Content -LiteralPath (Join-Path $payload '使用说明.html') -Encoding utf8

# Generate exact uninstall paths from the same file set used in the portable archive.
$entries = @(Get-ChildItem -LiteralPath $payload -Recurse -File)
$size = [Math]::Ceiling(($entries | Measure-Object Length -Sum).Sum / 1KB)
$remove = Join-Path $work 'remove-files.nsh'
$lines = @(
    foreach ($item in $entries) {
        'Delete "$INSTDIR\' + [IO.Path]::GetRelativePath($payload, $item.FullName) + '"'
    }
    foreach ($folder in (Get-ChildItem -LiteralPath $payload -Recurse -Directory | Sort-Object { $_.FullName.Length } -Descending)) {
        'RMDir "$INSTDIR\' + [IO.Path]::GetRelativePath($payload, $folder.FullName) + '"'
    }
)
$lines | Set-Content -LiteralPath $remove -Encoding utf8BOM
$options = @()
if ($version.Contains('-preview.')) { $options += '/DPREVIEW' }
& $MakeNsis @options '/INPUTCHARSET' 'UTF8' '/OUTPUTCHARSET' 'UTF8' '/V3' "/DVERSION=$version" "/DWIN_VERSION=$winVersion" "/DSIZE_KB=$size" "/DPAYLOAD=$payload" "/DREMOVE_FILES=$remove" "/DSETUP=$setup" (Join-Path $PSScriptRoot 'mac-desktop.nsi')
if ($LASTEXITCODE -or !(Test-Path -LiteralPath $setup)) { throw '安装包构建失败' }
if ((Get-Item -LiteralPath $setup).VersionInfo.ProductVersion -ne $version) { throw '安装包版本信息不匹配' }
[IO.Compression.ZipFile]::CreateFromDirectory($payload, $portable, [IO.Compression.CompressionLevel]::Optimal, $true)
$archive = [IO.Compression.ZipFile]::OpenRead($portable)
try {
    $packedFiles = @($archive.Entries | Where-Object Name)
    if ($packedFiles.Count -ne $entries.Count) { throw '便携包文件数量不符' }
    foreach ($item in $entries) {
        $name = 'MAC Desktop/' + [IO.Path]::GetRelativePath($payload,$item.FullName).Replace('\','/')
        $entry = $archive.GetEntry($name)
        if (!$entry -or $entry.Length -ne $item.Length) { throw "便携包内容不符 $name" }
    }
} finally { $archive.Dispose() }
$checksums = foreach ($path in @($setup,$portable)) {
    (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash.ToLowerInvariant() + '  ' + [IO.Path]::GetFileName($path)
}
$checksums | Set-Content -LiteralPath (Join-Path $dist 'SHA256SUMS.txt') -Encoding ascii
New-Item -ItemType Directory -Path $output | Out-Null
foreach ($path in (Get-ChildItem -LiteralPath $dist -File)) {
    [IO.File]::Copy($path.FullName, (Join-Path $output $path.Name), $false)
}
Write-Host "发布文件已生成 $output"
