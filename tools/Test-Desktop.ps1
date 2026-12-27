#requires -Version 7.2
# Run only named, isolated UI scenarios. Never start the entire ignored test set.
[CmdletBinding()]
param(
    [ValidateSet('Island','Launcher','Workload','QuickLook','Settings','Radios','Render','Package')]
    [string[]]$Scenario = @('Island', 'Launcher', 'Workload', 'QuickLook', 'Settings', 'Radios', 'Render'),
    [string]$PackageDirectory
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if (!$IsWindows -or ![Environment]::Is64BitProcess) { throw '请使用 64 位 Windows 上的 PowerShell 7.2 或以上版本' }
if (!$Scenario.Count) { throw '请选择至少一个场景' }
if ($Scenario -contains 'Package') {
    if (!$PackageDirectory) { throw '请用 -PackageDirectory 给出已解压的三个程序所在目录' }
    $PackageDirectory = (Resolve-Path -LiteralPath $PackageDirectory).Path
    foreach ($item in 'mac-desktop.exe','arke.exe','argus.exe') {
        if (!(Test-Path -LiteralPath (Join-Path $PackageDirectory $item) -PathType Leaf)) { throw "目录中缺少 $item" }
    }
}
$surface = 'native::surfaces::workload::live_desktop_event_load'
$plan = @{
    Island   = @('mac-desktop', $surface, 'FULLSCREEN')
    Launcher = @('mac-desktop', $surface, 'LAUNCH_DRAG')
    Workload = @('mac-desktop', $surface, '')
    QuickLook = @('mac-desktop', $surface, 'QUICK_LOOK')
    Settings = @('mac-desktop', $surface, 'PRESENTATION')
    Radios   = @('mac-desktop', 'controls::radios::tests::wireless_windows', '')
    Render   = @('mac-desktop', 'render_stress::live_rendered_launchpad_cycles', '')
    Package  = @('mac-desktop', 'native::stress::packaged::packaged_preview_windows', '')
}
# The surface scenarios intentionally reuse a test binary. Check the actual
# branch taken so that a stale variable cannot turn a partial run into a pass.
$evidence = @{
    Island   = @('Restored three private HWNDs', 'island tasks tab=true', 'independent 5s read times','overlay stays above Dock after 128 edge transitions','picker top and island stable samples=100 appbar_changes=0')
    Launcher = @('launch_drag group=true append=true')
    Workload = @('with_surfaces_document_files_verified=128', 'dock_pinned_restore samples=')
    QuickLook = @('quicklook selected=true plain_space=true ctrl_space=false folder=true pdf_pages=2 multi=true stale=0','desktop items mac_mode=true hidden=true restored=true widgets=true','desktop items mac_mode=false hidden=true restored=true widgets=true','quicklook sheet=true selected_last=true zoom=true pan=true rotated=true source_unchanged=true','folder palette real_click=true organizer=true profile=true reset=true')
    Settings = @('window-corners Settings maximized=true','window-corners Settings maximized=false','presentation page=accessibility changed=false persisted=true','wallpaper queue: two images','system switch speedup staged toggle and readback verified')
    Radios   = @('network editor: popup + settings')
    Render   = @('launch_view round=', 'launch_switch_search_clear=12', 'idle_launch_renders_per_2s=')
    Package  = @('packaged_preview panel=--settings', 'packaged_preview panel=--files', 'packaged_preview panel=--activity restored=8','packaged_preview panel=--files restored=4 settings=true','cold search from stdin with UTF-8 returned the expected file','Arke protected folders actual attributes and restart verified')
}
$root = Split-Path -Parent $PSScriptRoot
$session = Join-Path $root "Desktop\target\ui-tests\$([guid]::NewGuid().ToString('N'))"
[void][IO.Directory]::CreateDirectory($session)
Write-Host "本次测试目录 $session"
$prior = @{}
foreach ($v in Get-ChildItem -LiteralPath Env:) {
    if ($v.Name -like 'MAC_DESKTOP_*' -or $v.Name -eq 'DESKTOP_STDIN_WORKER') { $prior[$v.Name] = $v.Value }
}
function Clear-DesktopTestEnvironment {
    foreach ($v in Get-ChildItem -LiteralPath Env:) {
        if ($v.Name -like 'MAC_DESKTOP_*' -or $v.Name -eq 'DESKTOP_STDIN_WORKER') {
            # Empty variables still count as present to std::env::var_os.
            Remove-Item -LiteralPath "Env:$($v.Name)"
        }
    }
}
Push-Location -LiteralPath $root
try {
    Clear-DesktopTestEnvironment
    $images = @{}
    cargo test --workspace --bins --locked --features visual-tests --no-run --message-format=json-render-diagnostics |
        ForEach-Object {
            if ($_ -notlike '*"compiler-artifact"*' -or $_ -like '*"executable":null*') { return }
            $record = $_ | ConvertFrom-Json -AsHashtable
            if ($record.executable -and $record.profile.test -and $record.target.kind -contains 'bin') {
                $images[$record.target.name] = $record.executable
            }
        }
    if ($LASTEXITCODE) { throw "构建测试程序失败 $LASTEXITCODE" }
    foreach ($name in $Scenario | Select-Object -Unique) {
        Clear-DesktopTestEnvironment
        $bin, $test, $mode = $plan[$name]
        if (!$images.ContainsKey($bin)) { throw "缺少 $bin 的测试程序" }
        $env:MAC_DESKTOP_PROFILE = Join-Path $session $name
        if (Test-Path -LiteralPath $env:MAC_DESKTOP_PROFILE) { throw '拒绝复用测试配置' }
        if ($mode) { [Environment]::SetEnvironmentVariable("MAC_DESKTOP_$($mode)_ONLY", '1', 'Process') }
        if ($name -eq 'Package') { $env:MAC_DESKTOP_PREVIEW_BIN = Join-Path $PackageDirectory 'mac-desktop.exe' }
        if ($name -in 'Island','Settings') { $env:MAC_DESKTOP_CAPTURE_CAP = '1' }
        if ($name -eq 'Render') {
            $env:MAC_DESKTOP_FRAME_METRICS = '1'
            $env:MAC_DESKTOP_RENDER_ROUNDS = '8'
        }
        $log = Join-Path $session "$name.log"
        Write-Host "运行 $name"
        & $images[$bin] $test --ignored --exact --nocapture --test-threads=1 2>&1 |
            Tee-Object -FilePath $log
        $code = $LASTEXITCODE
        if ($code -ne 0 -or !(Select-String -LiteralPath $log -Pattern "^test result: ok\. 1 passed; 0 failed;" -Quiet)) {
            throw "检查未完成或未通过。请查看 $log"
        }
        foreach ($text in $evidence[$name]) {
            if (!(Select-String -LiteralPath $log -Pattern $text -SimpleMatch -Quiet)) {
                throw "缺少场景记录 $text，请查看 $log"
            }
        }
    }
    Write-Host "已验证所选场景。日志和画面仅用于本机检查，请勿上传个人资料。"
} finally {
    Clear-DesktopTestEnvironment
    foreach ($pair in $prior.GetEnumerator()) {
        [Environment]::SetEnvironmentVariable($pair.Key, $pair.Value, 'Process')
    }
    Pop-Location
}
