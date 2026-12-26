#requires -Version 7.2
# Emit a self-contained Windows dependency inventory. No source files, Cargo
# cache locations, local paths or credentials are included in the output.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$OutputFile,
    [string]$NsisCopying
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$root = Split-Path -Parent $PSScriptRoot
$target = [IO.Path]::GetFullPath($OutputFile, $PWD.Path)
if (Test-Path -LiteralPath $target) { throw "目标文件已存在 $target" }

Push-Location -LiteralPath $root
try {
    $raw = cargo metadata --locked --offline --format-version 1 --filter-platform x86_64-pc-windows-msvc
    if ($LASTEXITCODE) { throw '请先执行工作区的 Windows 构建，确保依赖就绪' }
    $meta = $raw | ConvertFrom-Json -AsHashtable -Depth 100
} finally {
    Pop-Location
}

$firstParty = @('desktop-kit','desktop-files','desktop-activity','mac-desktop')
$members = @($meta.packages | Where-Object { $_.id -in $meta.workspace_members })
if (Compare-Object $firstParty @($members.name)) { throw '工作区成员变更，请核对授权范围' }
foreach ($pkg in $members) {
    if (!$pkg.license_file -or ([IO.Path]::GetFullPath($pkg.license_file, (Split-Path -Parent $pkg.manifest_path)) -ne (Join-Path $root 'LICENSE'))) {
        throw "项目许可声明不符 $($pkg.name)"
    }
}
$packages = @($meta.packages | Where-Object { $_.id -notin $meta.workspace_members } |
    Sort-Object -Property name,version -Culture 'en-US' -CaseSensitive)
$supplement = Join-Path $PSScriptRoot 'notices'
$accesskit = Join-Path $root 'Runtime\accesskit_windows'
$apache = Join-Path $accesskit 'LICENSE-APACHE'
$chromium = Join-Path $supplement 'AccessKit-Chromium.txt'
$index = [Collections.Generic.List[string]]::new()
$sections = [Collections.Generic.List[string]]::new()
$texts = [Collections.Generic.Dictionary[string,string]]::new([StringComparer]::Ordinal)
function Add-NoticeText([string]$Content) {
    $Content = $Content.Replace(([string][char]13+[char]10),[string][char]10).TrimEnd()
    if (!$Content -or $Content.Contains([char]0)) { throw '发现空白或非文本许可文件' }
    if (!$texts.ContainsKey($Content)) {
        $id = 'L{0:D3}' -f (1+$texts.Count)
        $texts.Add($Content, $id)
        $sections.Add(('===== ' + $id + ' ====='))
        $sections.Add($Content)
        $sections.Add('')
    }
    $index.Add(('    [{0}]' -f $texts[$Content]))
}
function Add-NoticeFile([string]$Path) {
    Add-NoticeText ([IO.File]::ReadAllText($Path,[Text.UTF8Encoding]::new($false,$true)))
}

$allowed = @('MIT','Apache-2.0','Unicode-3.0','BSD-3-Clause','BSD-2-Clause','0BSD',
    'Unlicense','Zlib','CC0-1.0','MIT-0','ISC','bzip2-1.0.6','BSL-1.0')
foreach ($pkg in $packages) {
    $label = $pkg.name + ' ' + $pkg.version
    $lic = $pkg.license
    if (!$lic -or @($lic -split '[\s()/]+' | Where-Object { $_ -and $_ -notin @('OR','AND') -and $_ -notin $allowed }).Count) {
        throw "未审核的依赖许可 $label $lic"
    }
    if ($pkg.source -and $pkg.source -ne 'registry+https://github.com/rust-lang/crates.io-index') {
        throw "未审核的第三方来源 $label"
    }
    if (!$pkg.source -and $pkg.name -notin @('gpui-pre','gpui-pre-windows','accesskit_windows')) {
        throw "未审核的本地组件 $label"
    }
    $index.Add(("$label  |  " + $lic))
    $index.Add("    https://crates.io/crates/$($pkg.name)/$($pkg.version)")
    $folder = Split-Path -Parent $pkg.manifest_path
    $files = @(Get-ChildItem -LiteralPath $folder -File | Where-Object {
        $_.Name -match '^(UNLICENSE|LICEN[SC]E|COPYING|COPYRIGHT|NOTICE)'
    } | Sort-Object -Property Name -Culture 'en-US')
    foreach ($file in $files) { Add-NoticeFile $file.FullName }
    if ($pkg.name -in @('accesskit','accesskit_consumer','accesskit_windows')) {
        $index.Add('    Copyright 2021 The AccessKit Authors. All rights reserved.')
        $index.Add('    Copyright 2018 The Chromium Authors. All rights reserved.')
        Add-NoticeFile $chromium
    }
    if (!$files.Count) {
        switch ($label) {
            'alloc-stdlib 0.2.4' { Add-NoticeFile (Join-Path $supplement 'alloc-stdlib-BSD.txt') }
            'taffy 0.15.1' { Add-NoticeFile (Join-Path $supplement 'taffy-MIT.txt') }
            'pulp-wasm-simd-flag 0.1.1' {
                $pulp = @($packages | Where-Object { $_.name -eq 'pulp' -and $_.version -eq '0.22.3' })
                if ($pulp.Count -ne 1) { throw '请核对 pulp 的 MIT 许可' }
                Add-NoticeFile (Join-Path (Split-Path -Parent $pulp[0].manifest_path) 'LICENSE')
            }
            { $_ -in 'seahash 4.1.0','simd_helpers 0.1.0' } {
                $names = @($pkg.authors | ForEach-Object { ($_ -split '<')[0].Trim() }) -join ', '
                if (!$names) { throw "缺少作者信息 $label" }
                $mit = [IO.File]::ReadAllText((Join-Path $supplement 'MIT.txt'))
                Add-NoticeText ($mit.Replace('<year> <copyright holders>', $names))
            }
            default {
                if ($lic -notmatch '\bApache-2\.0\b' -or $lic -match '\bAND\b') {
                    throw "缺少许可正文 $label"
                }
                if ($pkg.name -in 'russh','russh-cryptovec') { $index.Add('    Copyright 2016 Pierre-Étienne Meunier') }
                Add-NoticeFile $apache
            }
        }
    }
    $index.Add('')
}
if ($NsisCopying) { $index.Add('NSIS installation system  |  zlib compressor'); Add-NoticeFile $NsisCopying }
$lines = @(
    'MAC Desktop  |  Third-party notices'
    ''
    "Windows x86_64 MSVC  |  $($packages.Count) Cargo packages, including build and test dependencies."
    'These components retain their own licenses. See the identifiers in square brackets for the license texts below.'
    'Versions of gpui-pre, gpui-pre-windows and accesskit_windows include the patches described in UPSTREAM.md.'
    ''
    $index
    ''
    $sections
)
[IO.File]::WriteAllText($target, ($lines -join [char]10), [Text.UTF8Encoding]::new($false))
Write-Host "$($packages.Count) 个依赖，$($texts.Count) 份去重后的许可与版权声明"
