#requires -Version 7.2
[CmdletBinding()]
param(
    [string]$ArkeExe,
    [string]$MakeNsis,
    [string]$OutputRoot,
    [string]$ArgusExe
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$desktop = Split-Path -Parent $PSScriptRoot
$root = Split-Path -Parent $desktop
if (!$OutputRoot) { $OutputRoot = Join-Path $root '发布' }
if (!$ArkeExe) { $ArkeExe = Join-Path $root 'build-arke\release-fast\arke.exe' }
$ArkeExe = (Resolve-Path -LiteralPath $ArkeExe).Path
if (!$ArgusExe) { $ArgusExe = Join-Path $root 'build-argus\quick\argus.exe' }
$ArgusExe = (Resolve-Path -LiteralPath $ArgusExe).Path
$argusFiles = foreach ($file in 'LICENSE', 'THIRD-PARTY-NOTICES.txt', 'SOURCE.md') {
    (Resolve-Path -LiteralPath (Join-Path $root "Argus\$file")).Path
}
if (!$MakeNsis) {
    $MakeNsis = (Get-Command makensis.exe -CommandType Application -ErrorAction Stop).Source
}
$MakeNsis = (Resolve-Path -LiteralPath $MakeNsis).Path
$version = (Select-String -LiteralPath (Join-Path $desktop 'Cargo.toml') -Pattern '^version = "([^"]+)"').Matches[0].Groups[1].Value
if ($version -notmatch '^(\d+\.\d+\.\d+)(?:-preview\.(\d+))?$') { throw "不支持的版本格式 $version" }
$winVersion = $Matches[1] + '.' + $(if ($Matches.ContainsKey(2)) { $Matches[2] } else { '0' })
$output = Join-Path ([IO.Path]::GetFullPath($OutputRoot, $PWD.Path)) "v$version"
if (Test-Path -LiteralPath $output) { throw "已存在的版本不能覆盖。$output" }
$target = Join-Path $desktop 'target'
$work = Join-Path $target "release-packaging\$version\$([guid]::NewGuid().ToString('N'))"
$payload = Join-Path $work 'MAC Desktop'
$dist = Join-Path $work 'dist'
New-Item -ItemType Directory -Path $payload,$dist | Out-Null
$stem = "MAC-Desktop-$version-Windows-x64"
$setup = Join-Path $dist "$stem-Setup.exe"
$portable = Join-Path $dist "$stem-Portable.zip"

Push-Location -LiteralPath $desktop
try {
    cargo build --locked --profile dist --bin mac-desktop --target-dir $target
    if ($LASTEXITCODE) { throw '桌面构建失败' }
    cargo test --locked --profile dist --bin mac-desktop --target-dir $target -- --test-threads=1
    if ($LASTEXITCODE) { throw '桌面测试未通过' }
} finally {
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

$exe = Join-Path $target 'dist\mac-desktop.exe'
Confirm-X64Image $exe
Confirm-X64Image $ArkeExe
Confirm-X64Image $ArgusExe
if ((Get-Item -LiteralPath $exe).VersionInfo.ProductVersion -ne $version) { throw '桌面版本信息不匹配' }
Copy-Item -LiteralPath $exe -Destination $payload
Copy-Item -LiteralPath $ArkeExe -Destination (Join-Path $payload 'arke.exe')
Copy-Item -LiteralPath $ArgusExe -Destination (Join-Path $payload 'argus.exe')
@('@echo off', 'start "" "%~dp0mac-desktop.exe" --export-logs') |
    Set-Content -LiteralPath (Join-Path $payload '导出诊断日志.cmd') -Encoding ascii
@(
    '@echo off'
    'setlocal DisableDelayedExpansion'
    'if not defined LOCALAPPDATA exit /b 2'
    'set "MAC_DESKTOP_PROFILE=%LOCALAPPDATA%\MAC Desktop\Preview"'
    'start "" "%~dp0mac-desktop.exe" --preview --preserve-explorer --launchpad'
) | Set-Content -LiteralPath (Join-Path $payload '预览启动台.cmd') -Encoding ascii
$manual = Join-Path $root '试用版'
# Keep the payload explicit. Never copy local settings, browser data or the working directory.
$files = @(
    '使用说明.md', 'Windows设置清单.html',
    'licenses\Arke\LICENSE', 'licenses\Arke\NOTICE',
    'licenses\Arke\THIRD_PARTY_LICENSES.md', 'licenses\Arke\THIRD_PARTY_NOTICES.md',
    'licenses\MAC-UI\LICENSE', 'licenses\MAC-UI\NOTICE.md',
    'licenses\MacTahoe\COPYING', 'licenses\MacTahoe\NOTICE.md',
    'licenses\MacTahoe\file-manager.svg', 'licenses\MacTahoe\preferences-system.svg'
)
foreach ($file in $files) {
    $dest = Join-Path $payload $file
    [IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($dest)) | Out-Null
    Copy-Item -LiteralPath (Join-Path $manual $file) -Destination $dest
}
Copy-Item -LiteralPath (Join-Path $root 'LICENSE') -Destination (Join-Path $payload 'LICENSE.txt')
foreach ($notice in 'LICENSING.md','UPSTREAM.md') {
    Copy-Item -LiteralPath (Join-Path $root $notice) -Destination $payload
}
$argusLicenses = Join-Path $payload 'licenses\Argus'
[IO.Directory]::CreateDirectory($argusLicenses) | Out-Null
Copy-Item -LiteralPath $argusFiles -Destination $argusLicenses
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
& $MakeNsis '/INPUTCHARSET' 'UTF8' '/V3' "/DVERSION=$version" "/DWIN_VERSION=$winVersion" "/DSIZE_KB=$size" "/DPAYLOAD=$payload" "/DREMOVE_FILES=$remove" "/DSETUP=$setup" (Join-Path $PSScriptRoot 'mac-desktop.nsi')
if ($LASTEXITCODE -or !(Test-Path -LiteralPath $setup)) { throw '安装包构建失败' }
if ((Get-Item -LiteralPath $setup).VersionInfo.ProductVersion -ne $version) { throw '安装包版本信息不匹配' }
[IO.Compression.ZipFile]::CreateFromDirectory($payload, $portable, [IO.Compression.CompressionLevel]::Optimal, $true)
$checksums = foreach ($path in @($setup,$portable)) {
    (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash.ToLowerInvariant() + '  ' + [IO.Path]::GetFileName($path)
}
$checksums | Set-Content -LiteralPath (Join-Path $dist 'SHA256SUMS.txt') -Encoding ascii
New-Item -ItemType Directory -Path $output | Out-Null
foreach ($path in (Get-ChildItem -LiteralPath $dist -File)) {
    [IO.File]::Copy($path.FullName, (Join-Path $output $path.Name), $false)
}
Write-Host "发布文件已生成 $output"
