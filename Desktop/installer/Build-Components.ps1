#requires -Version 7.2
# Each program has its own Cargo.lock, runtime linkage and resource compiler.
[CmdletBinding()]
param(
    [ValidateSet('Arke','Argus')][string[]]$Component = @('Arke','Argus'),
    [string]$TargetDirectory
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$root = (Get-Item -LiteralPath $PSScriptRoot).Parent.Parent.FullName
if (!$TargetDirectory) { $TargetDirectory = Join-Path $root 'Desktop\target\components' }
$target = [IO.Path]::GetFullPath($TargetDirectory, $PWD.Path)
$paths = @{
    Arke = Join-Path $root 'Arke-Tahoe-Glass\Arke'
    Argus = Join-Path $root 'Argus'
}
$names = 'CARGO_TARGET_DIR','CARGO_ENCODED_RUSTFLAGS','ARGUS_BUILD_METADATA','ARKE_RELEASES_REPO','ARKE_CHANNEL','ARKE_VERSION','ARKE_COMMIT','ARGUS_BUILD_ASSETS'
$original = @{}
foreach ($key in $names) { $original[$key] = [Environment]::GetEnvironmentVariable($key,'Process') }
$flags = @()
if ($env:CARGO_ENCODED_RUSTFLAGS) { $flags += $env:CARGO_ENCODED_RUSTFLAGS.Split([char]31) }
elseif ($env:RUSTFLAGS) { $flags += $env:RUSTFLAGS.Split(' ',[StringSplitOptions]::RemoveEmptyEntries) }
foreach ($pair in @(
    @($env:USERPROFILE, '/build/home'), @($env:CARGO_HOME, '/build/cargo'), @($env:RUSTUP_HOME, '/build/rustup'),
    @($root, '/build/mac-desktop'), @($target,'/build/components')
)) {
    $prefix,$alias = $pair
    if ($prefix -and [IO.Path]::IsPathFullyQualified($prefix)) {
        $flags += "--remap-path-prefix=$prefix=$alias"
        $flags += "--remap-path-prefix=$($prefix.Replace('\','/'))=$alias"
    }
}
try {
    foreach ($name in $Component | Select-Object -Unique) {
        $env:CARGO_TARGET_DIR = Join-Path $target $name
        [void][IO.Directory]::CreateDirectory($env:CARGO_TARGET_DIR)
        Push-Location -LiteralPath $paths[$name]
        try {
            if ($name -eq 'Arke') {
                $env:CARGO_ENCODED_RUSTFLAGS = ($flags + @('-C','target-feature=+crt-static')) -join [char]31
                # Use the vendored workspace version. This edition is updated with MAC Desktop.
                foreach ($key in 'ARKE_RELEASES_REPO','ARKE_VERSION','ARKE_CHANNEL') {
                    Remove-Item -LiteralPath "Env:$key" -ErrorAction SilentlyContinue
                }
                $env:ARKE_COMMIT = 'cbfdc017+desktop'
                cargo build --locked --release --bin arke
            } else {
                # Argus configures its own runtime linkage and embeds two task manager helpers.
                $env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]31
                $env:ARGUS_BUILD_ASSETS = Join-Path $env:CARGO_TARGET_DIR 'release'
                $desktopVersion = (Select-String -LiteralPath (Join-Path $root 'Cargo.toml') -Pattern '^version = "([^"]+)"').Matches[0].Groups[1].Value
                $env:ARGUS_BUILD_METADATA = 'macdesktop.' + ($desktopVersion -replace '\+','.')
                node scripts/build.mjs
            }
            if ($LASTEXITCODE) { throw "$name 构建失败 ($LASTEXITCODE)" }
            $output = Join-Path $env:CARGO_TARGET_DIR ("release\" + $name.ToLowerInvariant() + '.exe')
            if (!(Test-Path -LiteralPath $output -PathType Leaf)) { throw "缺少输出文件 $output" }
            Write-Host "$output  $((Get-Item -LiteralPath $output).VersionInfo.ProductVersion)"
        } finally { Pop-Location }
    }
} finally {
    foreach ($key in $names) {
        if ($null -eq $original[$key]) { Remove-Item -LiteralPath "Env:$key" -ErrorAction SilentlyContinue }
        else { [Environment]::SetEnvironmentVariable($key,$original[$key],'Process') }
    }
}
