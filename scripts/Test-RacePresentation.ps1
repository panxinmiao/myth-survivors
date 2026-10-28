[CmdletBinding()]
param(
    [string]$Executable = '',
    [string]$Data = '',
    [int[]]$Races = @(1,2,3,4,5,6,7,8)
)
# Opt-in GPU evidence, using generated profiles only. No OS input or audio acceptance.
$ErrorActionPreference = 'Stop'
$taskRoot = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
if (-not $Executable) { $Executable = Join-Path $taskRoot 'target\release\myth-survivors.exe' }
if (-not $Data) { $Data = Join-Path $taskRoot 'assets\packs\myth-survivors.mpq' }
if (-not (Test-Path -LiteralPath $Executable -PathType Leaf)) { throw 'Build the native release first.' }
if (-not (Test-Path -LiteralPath $Data -PathType Leaf)) { throw 'An independent MPQ bundle file is required.' }
if ($Races | Where-Object { $_ -lt 1 -or $_ -gt 8 }) { throw 'Race IDs must be 1 through 8.' }
$taskOutput = Join-Path $taskRoot 'artifacts\race-contract\gpu-bodies'
New-Item -ItemType Directory -Force -Path $taskOutput | Out-Null
$taskSourceNames = @('', 'Human', 'Orc', 'Dwarf', 'NightElf', 'Scourge', 'Tauren', 'Gnome', 'Troll')
$taskBeforeBase = $env:MYTH_WOW_BASE_DATA
$env:MYTH_WOW_BASE_DATA = Join-Path $taskOutput 'nonexistent-supplemental-sentinel'
$taskResults = @()
try {
    foreach ($taskRace in $Races) {
        foreach ($taskSex in @(0,1)) {
            $taskName = "race-$taskRace-sex-$taskSex"
            $taskProfileDir = Join-Path $taskOutput $taskName
            New-Item -ItemType Directory -Force -Path $taskProfileDir | Out-Null
            $taskProfilePath = Join-Path $taskProfileDir 'equipment-v1.json'
            $taskProfile = [ordered]@{
                format = 'myth-survivors-equipment'; version = 4; discovered_jewelry = @()
                classes = [ordered]@{'1' = [ordered]@{
                    owned = @(); equipped = @($null) * 10
                    talents = [ordered]@{total_xp=0; active_loadout=0; loadouts=@(@{},@{},@{})}
                    appearance = [ordered]@{race_id=$taskRace; sex=$taskSex; skin=0; face=0; hair_style=0; hair_color=0; facial_hair=0; visual_overrides=@($null) * 10}
                }}
            } | ConvertTo-Json -Depth 12
            if (Test-Path -LiteralPath $taskProfilePath) {
                $taskExisting = Get-Content -LiteralPath $taskProfilePath -Raw
                if ($taskExisting -ne $taskProfile) { throw "Existing fixture differs: $taskProfilePath" }
            } else {
                [IO.File]::WriteAllText($taskProfilePath, $taskProfile, [Text.UTF8Encoding]::new($false))
            }
            $taskBefore = (Get-FileHash -LiteralPath $taskProfilePath -Algorithm SHA256).Hash
            $taskPng = Join-Path $taskOutput "$taskName.png"
            $taskArgs = @('--data', $Data, '--class', 'warrior', '--region', 'elwynn', '--profile-dir', $taskProfileDir,
                '--capture', $taskPng, '--capture-ui', 'armory-profile', '--capture-ui-time', '0.2', '--size', '1280x720', '--audio', 'false')
            # Start-Process joins ArgumentList; explicitly quote paths, never use a shell.
            $taskQuoted = $taskArgs | ForEach-Object { '"' + $_.Replace('"','\"') + '"' }
            $taskStarted = [DateTime]::UtcNow
            $taskProcess = Start-Process -FilePath $Executable -ArgumentList $taskQuoted -WorkingDirectory $taskRoot -WindowStyle Hidden -PassThru `
                -RedirectStandardOutput (Join-Path $taskOutput "$taskName.stdout.log") -RedirectStandardError (Join-Path $taskOutput "$taskName.stderr.log")
            $taskProcess.WaitForExit()
            if ($taskProcess.ExitCode -ne 0) { throw "$taskName capture exited $($taskProcess.ExitCode)" }
            if (-not (Test-Path -LiteralPath $taskPng -PathType Leaf)) { throw "$taskName did not produce a PNG" }
            if ((Get-Item -LiteralPath $taskPng).LastWriteTimeUtc -lt $taskStarted) { throw "$taskName only has a stale PNG" }
            $taskReport = Get-Content -LiteralPath ([IO.Path]::ChangeExtension($taskPng, '.json')) -Raw | ConvertFrom-Json
            $taskSexName = if ($taskSex -eq 0) { 'Male' } else { 'Female' }
            $taskExpected = "Character\$($taskSourceNames[$taskRace])\$taskSexName\$($taskSourceNames[$taskRace])$taskSexName.m2"
            if ($taskReport.scene.actor_pose.source -ine $taskExpected -or $taskReport.scene.actor_pose.error) { throw "$taskName has the wrong source pose or an animation error" }
            $taskAfter = (Get-FileHash -LiteralPath $taskProfilePath -Algorithm SHA256).Hash
            if ($taskBefore -ne $taskAfter) { throw "$taskName modified the isolated read-only fixture" }
            $taskResults += @{race=$taskRace; sex=$taskSex; source=$taskReport.scene.actor_pose.source; bones=$taskReport.scene.actor_pose.bones; png=$taskPng; profile_unchanged=$true}
            Write-Output "${taskName}: captured source body and UI"
        }
    }
    @{scope='Native headless GPU final surface, baseline appearance; no OS input or listening acceptance'; executable_sha256=(Get-FileHash -LiteralPath $Executable -Algorithm SHA256).Hash.ToLowerInvariant(); cases=$taskResults} |
        ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $taskOutput 'report.json') -Encoding utf8
} finally {
    $env:MYTH_WOW_BASE_DATA = $taskBeforeBase
}
