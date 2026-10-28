[CmdletBinding()]
param(
    [string]$Data = '',
    [string]$Bind = '127.0.0.1:8090',
    [switch]$Offline,
    [switch]$NoBuild
)
$ErrorActionPreference = 'Stop'
$taskRoot = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
if (-not $Data) { $Data = Join-Path $taskRoot 'assets\packs\myth-survivors.mpq' }
$taskData = (Resolve-Path -LiteralPath $Data).Path
if (-not (Test-Path -LiteralPath $taskData -PathType Leaf) -or [IO.Path]::GetExtension($taskData) -ine '.mpq') {
    throw 'Web hosting requires one independently built Myth MPQ file.'
}
$taskDist = Join-Path $taskRoot 'web\dist'
foreach ($taskName in @('index.html', 'boot.js', 'myth_survivors.js', 'myth_survivors_bg.wasm')) {
    if (-not (Test-Path -LiteralPath (Join-Path $taskDist $taskName) -PathType Leaf)) { throw "Missing Web build file $taskName. Run scripts/Build-Web.ps1 first." }
}
$taskExe = Join-Path $taskRoot 'target\release\survivors-web-host.exe'
Push-Location -LiteralPath $taskRoot
try {
    if (-not $NoBuild) {
        $taskArgs = @('build', '--release', '--locked', '--target-dir', (Join-Path $taskRoot 'target'), '-p', 'survivors_web_host', '--bin', 'survivors-web-host')
        if ($Offline) { $taskArgs += '--offline' }
        & cargo @taskArgs
        if ($LASTEXITCODE -ne 0) { throw 'Web host build failed.' }
    }
    if (-not (Test-Path -LiteralPath $taskExe -PathType Leaf)) { throw 'Web host executable is missing.' }
    Write-Output "Serving Myth Survivors at http://$Bind/ (Ctrl+C to stop)."
    & $taskExe --data $taskData --www $taskDist --bind $Bind
    if ($LASTEXITCODE -ne 0) { throw "Web host exited with code $LASTEXITCODE" }
}
finally { Pop-Location }
