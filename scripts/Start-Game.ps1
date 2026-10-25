[CmdletBinding()]
param(
    [UInt64]$Seed = 42,
    [ValidatePattern('^\d+x\d+$')][string]$Size = '1440x900',
    [string]$Data = (Join-Path $PSScriptRoot '../Data'),
    [bool]$Audio = $true
)
$ErrorActionPreference = 'Stop'
$taskRoot = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$taskExe = Join-Path $taskRoot 'target\release\myth-survivors.exe'
if (-not (Test-Path -LiteralPath $taskExe -PathType Leaf)) { throw 'Run scripts/Build.ps1 first.' }
if (-not (Test-Path -LiteralPath (Join-Path $taskRoot 'cache\original-client\manifest.json'))) { throw 'Run scripts/Import-Client.ps1 first.' }
if (-not (Test-Path -LiteralPath $Data -PathType Container)) { throw "Missing original client Data: $Data" }
$taskExisting = @(Get-Process -Name 'myth-survivors' -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $taskExe })
if ($taskExisting.Count) { Write-Output "Already running. PID: $($taskExisting.Id -join ', ')"; return }
$taskLogs = Join-Path $taskRoot 'runs'
New-Item -ItemType Directory -Force -Path $taskLogs | Out-Null
$taskStamp = Get-Date -Format 'yyyyMMdd-HHmmss-fff'
# Player-facing interactive game, not a background helper.
$taskProcess = Start-Process -FilePath $taskExe -WorkingDirectory $taskRoot -WindowStyle Normal -PassThru `
    -ArgumentList @('--seed', $Seed.ToString(), '--size', $Size, '--data', ('"' + $Data + '"'), '--audio', $Audio.ToString().ToLowerInvariant()) `
    -RedirectStandardOutput (Join-Path $taskLogs "$taskStamp.stdout.log") `
    -RedirectStandardError (Join-Path $taskLogs "$taskStamp.stderr.log")
Write-Output "Myth Survivors PID: $($taskProcess.Id)"
