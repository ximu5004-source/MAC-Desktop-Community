#requires -Version 7.2
[CmdletBinding()]
param([Parameter(Mandatory)][string]$OutputFile)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$target = [IO.Path]::GetFullPath($OutputFile, $PWD.Path)
if (Test-Path -LiteralPath $target) { throw "目标文件已存在 $target" }
$root = Split-Path -Parent $PSScriptRoot
$source = Join-Path $root 'Desktop\src\settings_index.tsv'
$ids = [Collections.Generic.HashSet[string]]::new()
$records = foreach ($line in [IO.File]::ReadLines($source)) {
    $fields = $line.Split([char]9)
    if ($fields.Length -ne 7 -or !$ids.Add($fields[3])) { throw '索引格式异常或存在重复项' }
    $category,$topic,$name,$id,$keywords,$route,$action = $fields
    $mode = if ($action.StartsWith('switch.')) { 1 }
        elseif ($action -ne '-') { 2 }
        elseif ($route -ne '-') { 3 }
        else { 4 }
    ,@($category,$topic,$name,$keywords,$mode,$route,$action.StartsWith('local.'))
}
$template = [IO.File]::ReadAllText((Join-Path $PSScriptRoot 'Catalog.html'))
# Keep even vendor-supplied labels and URLs inert. No external resources.
$json = ConvertTo-Json -InputObject $records -Depth 5 -EscapeHandling EscapeHtml -Compress
[IO.File]::WriteAllText($target, $template.Replace('/* catalogue */[]',$json),[Text.UTF8Encoding]::new($false))
Write-Host "$($ids.Count) 条设置记录"
