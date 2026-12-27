#requires -Version 7.2
# Build a private copy of the installer template. Never run the production
# installer here. The shortcut, registry keys and mutex are unique to the test.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Payload,
    [string]$MakeNsis = "$env:LOCALAPPDATA\tauri\NSIS-3.13\makensis.exe"
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if (!$IsWindows -or ![Environment]::Is64BitProcess) { throw '需要 64 位 Windows 与 PowerShell' }
$root = Split-Path -Parent $PSScriptRoot
$Payload = (Resolve-Path -LiteralPath $Payload).ProviderPath
$MakeNsis = (Resolve-Path -LiteralPath $MakeNsis).ProviderPath
$bin = Get-Item -LiteralPath (Join-Path $Payload 'mac-desktop.exe')
$version = $bin.VersionInfo.ProductVersion
if ($version -notmatch '^\d+\.\d+\.\d+$') { throw '需要完整的正式构建目录' }
$build = Split-Path -Parent $Payload
$include = Join-Path $build 'remove-files.nsh'
if (!(Test-Path -LiteralPath $include -PathType Leaf)) { throw '需要打包步骤生成的卸载清单' }
$files = @(Get-ChildItem -LiteralPath $Payload -File -Recurse)
foreach ($name in 'arke.exe','argus.exe','portable.txt','MacTahoe/COPYING','MacTahoe/file-manager.svg','MacTahoe/preferences-system.svg','licenses/Desktop/launchpad.svg','licenses/Arke/NOTICE','licenses/Argus/SOURCE.md') {
    if (!(Test-Path -LiteralPath (Join-Path $Payload $name) -PathType Leaf)) { throw "构建缺少 $name" }
}

$id = [guid]::NewGuid().ToString('N')
$work = Join-Path $build "setup-check-$id"
$target = Join-Path $work '程序 目录'
$occupied = Join-Path $work '已有文件'
$token = "MACDesktopTest$id"
$unkey = "Software\$token"
$runkey = "Software\$($token)Run"
$reg = "HKCU:\$unkey"
$lnk = Join-Path $work 'MAC Desktop.lnk'
if ((Test-Path -LiteralPath $work) -or (Test-Path -LiteralPath $reg) -or (Test-Path -LiteralPath "HKCU:\$runkey")) { throw '临时目录或注册项已存在' }
[void][IO.Directory]::CreateDirectory($work)
[void][IO.Directory]::CreateDirectory("$work\desk")
[void][IO.Directory]::CreateDirectory($occupied)
foreach ($p in $work,$root,$build) {
    if ($p.IndexOfAny([char[]]'$"') -ge 0) { throw '测试目录包含 NSIS 保留字符' }
}

$template = [IO.File]::ReadAllText((Join-Path $root 'Desktop\installer\mac-desktop.nsi'))
$icon = 'Desktop\assets\Icons\icon.ico'
$template = $template.Replace("..\..\$icon", "$root\$icon").Replace('$SMPROGRAMS', $work).Replace('$DESKTOP', "$work\desk").Replace('$LOCALAPPDATA', $work)
$template = $template.Replace('Software\Microsoft\Windows\CurrentVersion\Uninstall\MACDesktop', $unkey).Replace('Software\Microsoft\Windows\CurrentVersion\Run', $runkey).Replace('Local\MACDesktop.UserSetup', "Local\$token")
if ($template -match 'Software\\Microsoft|\$(SMPROGRAMS|DESKTOP|LOCALAPPDATA)' -or !$template.Contains($unkey) -or !$template.Contains($runkey)) {
    throw '未能隔离注册表和快捷方式'
}
# The isolated install deliberately has no real Windows association to remove.
# Model both exit codes here. The file manager tests check the actual handler.
$cleanup = 'ExecWait ''"$INSTDIR\arke.exe" --desktop-remove-integrations'' $0'
if (!$template.Contains($cleanup)) { throw '未找到文件夹关联还原步骤' }
$template = $template.Replace($cleanup, @'
        StrCpy $0 0
        IfFileExists "$INSTDIR\refuse-cleanup.test" 0 +2
        StrCpy $0 1
'@)
$source = Join-Path $work 'test.nsi'
$setup = Join-Path $work 'install.exe'
[IO.File]::WriteAllText($source,$template)
& $MakeNsis '/INPUTCHARSET' 'UTF8' '/OUTPUTCHARSET' 'UTF8' '/V2' "/DVERSION=$version" "/DWIN_VERSION=$version.0" '/DSIZE_KB=150000' "/DPAYLOAD=$Payload" "/DREMOVE_FILES=$include" "/DSETUP=$setup" $source
if ($LASTEXITCODE) { throw '隔离安装程序编译失败' }
function Invoke-InstallerCase([string]$Path, [string]$Arguments, [int]$Expected) {
    $process = Start-Process -FilePath $Path -ArgumentList $Arguments -PassThru -WindowStyle Hidden -WorkingDirectory $work
    if (!$process.WaitForExit(90000)) { throw '安装或卸载超时' }
    if ($process.ExitCode -ne $Expected) { throw "预期退出码 $Expected，实际 $($process.ExitCode)" }
}
Set-Content -LiteralPath "$occupied\保留.txt" 'preserve'
Invoke-InstallerCase $setup "/S /D=$occupied" 2
if ((Test-Path -LiteralPath $reg) -or @(Get-ChildItem -LiteralPath $occupied).Count -ne 1) { throw '已有目录被修改' }
Write-Host '已拒绝写入非空目录'
Invoke-InstallerCase $setup "/S /D=$target" 0
if ((Get-ItemPropertyValue -LiteralPath $reg -Name InstallLocation) -ne $target) { throw '安装路径不匹配' }
$shell = New-Object -ComObject WScript.Shell
if (!(Test-Path -LiteralPath $lnk) -or $shell.CreateShortcut($lnk).TargetPath -ne "$target\mac-desktop.exe") { throw '快捷方式目标不匹配' }
foreach ($f in $files) {
    $copy = Join-Path $target ([IO.Path]::GetRelativePath($Payload, $f.FullName))
    if ((Get-FileHash -LiteralPath $f.FullName).Hash -ne (Get-FileHash -LiteralPath $copy).Hash) { throw "安装内容不一致 $copy" }
}
Write-Host "已核对 $($files.Count) 个安装文件、临时注册项和菜单快捷方式"
$uninstall = Join-Path $target 'Uninstall MAC Desktop.exe'
[void][IO.Directory]::CreateDirectory("$target\data")
Set-Content -LiteralPath "$target\data\保留.txt" 'keep data'
Set-Content -LiteralPath "$target\用户文件.txt" 'keep file'
foreach ($name in 'mac-desktop.exe','arke.exe','argus.exe') {
    $handle = [IO.File]::Open((Join-Path $target $name),'Open','Read','None')
    try {
        Invoke-InstallerCase $setup "/S /D=$target" 2
        Invoke-InstallerCase $uninstall "/S _?=$target" 2
    } finally { $handle.Dispose() }
    if (!(Test-Path -LiteralPath $reg) -or !(Test-Path -LiteralPath $lnk)) { throw '拒绝写入后丢失注册项' }
}
Write-Host '三个程序任一被占用时均会拒绝升级和卸载'
Invoke-InstallerCase $setup "/S /D=$target" 0
$failure = Join-Path $target 'refuse-cleanup.test'
[IO.File]::WriteAllText($failure, '')
Invoke-InstallerCase $uninstall "/S _?=$target" 2
if (!(Test-Path -LiteralPath "$target\arke.exe") -or !(Test-Path -LiteralPath $reg)) {
    throw '还原文件夹关联失败时未能保留安装目录'
}
Remove-Item -LiteralPath $failure
Invoke-InstallerCase $uninstall '/S' 0
$timer = [Diagnostics.Stopwatch]::StartNew()
while (((Test-Path -LiteralPath $reg) -or (Test-Path -LiteralPath $uninstall)) -and $timer.Elapsed.TotalSeconds -lt 30) {
    Start-Sleep -Milliseconds 90
}
if ((Test-Path -LiteralPath $reg) -or (Test-Path -LiteralPath $lnk)) { throw '卸载注册清理失败' }
$remaining = @(Get-ChildItem -LiteralPath $target -Recurse -File)
if ($remaining.Count -ne 2 -or (Get-Content -LiteralPath "$target\用户文件.txt") -ne 'keep file' -or (Get-Content -LiteralPath "$target\data\保留.txt") -ne 'keep data') {
    throw '卸载后用户文件或组件数据异常'
}
Write-Host '原位升级和卸载通过，用户文件与 Arke 数据保留'
