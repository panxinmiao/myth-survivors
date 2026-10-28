[CmdletBinding()]
param([string]$Executable = '')
$ErrorActionPreference = 'Stop'
$taskRoot = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
if (-not $Executable) { $Executable = Join-Path $taskRoot 'target\release\myth-survivors.exe' }
$taskOutput = Join-Path $taskRoot 'artifacts\preview-faerie-fix'
New-Item -ItemType Directory -Force -Path $taskOutput | Out-Null
$taskProfiles = @{}
foreach ($taskSpec in @(@('tauren',1,6,0), @('druid',11,4,1))) {
    $taskDirectory = Join-Path $taskOutput "profiles\$($taskSpec[0])"
    New-Item -ItemType Directory -Force -Path $taskDirectory | Out-Null
    $taskPath = Join-Path $taskDirectory 'equipment-v1.json'
    $taskClasses = [ordered]@{}
    $taskClasses[[string]$taskSpec[1]] = [ordered]@{
        owned=@(); equipped=@($null)*10
        talents=@{total_xp=0; active_loadout=0; loadouts=@(@{},@{},@{})}
        appearance=@{race_id=$taskSpec[2]; sex=$taskSpec[3]; skin=0; face=0; hair_style=0; hair_color=0; facial_hair=0; visual_overrides=@($null)*10}
    }
    $taskProfile = @{format='myth-survivors-equipment'; version=4; classes=$taskClasses; discovered_jewelry=@()} | ConvertTo-Json -Depth 12
    if (-not (Test-Path -LiteralPath $taskPath)) {
        [IO.File]::WriteAllText($taskPath, $taskProfile, [Text.UTF8Encoding]::new($false))
    }
    $taskProfiles[$taskSpec[0]] = $taskDirectory
}
$taskCases = @(
    @{name='rotate-left'; class='warrior'; profile='tauren'; extra=@('--capture-ui','armory-profile','--capture-ui-motion','rotate-left','--capture-ui-time','3')},
    @{name='rotate-right'; class='druid'; profile='druid'; extra=@('--capture-ui','armory-profile','--capture-ui-motion','rotate-right','--capture-ui-time','3')},
    @{name='faerie-first'; class='druid'; profile='druid'; extra=@('--effect','faerie_fire','--capture-seconds','1.2')},
    @{name='faerie-replaced'; class='druid'; profile='druid'; extra=@('--effect','faerie_fire','--capture-seconds','2.4')},
    @{name='faerie-ended'; class='druid'; profile='druid'; extra=@('--effect','faerie_fire','--capture-seconds','4.8')}
)
$taskResults = @()
$taskOldBase = $env:MYTH_WOW_BASE_DATA
$env:MYTH_WOW_BASE_DATA = Join-Path $taskOutput 'nonexistent-supplemental-sentinel'
try {
    foreach ($taskCase in $taskCases) {
        $taskName = $taskCase.name
        $taskProfilePath = Join-Path $taskProfiles[$taskCase.profile] 'equipment-v1.json'
        $taskBefore = (Get-FileHash -LiteralPath $taskProfilePath).Hash
        $taskPng = Join-Path $taskOutput "$taskName.png"
        $taskArgs = @('--data', (Join-Path $taskRoot 'assets\packs\myth-survivors.mpq'), '--class', $taskCase.class,
            '--region','elwynn','--profile-dir',$taskProfiles[$taskCase.profile], '--capture',$taskPng,'--size','1280x720','--audio','false') + $taskCase.extra
        if ($taskName.StartsWith('rotate-')) { $taskArgs += @('--capture-frames', (Join-Path $taskOutput "$taskName-frames")) }
        $taskQuoted = $taskArgs | ForEach-Object { '"' + $_.Replace('"','\"') + '"' }
        $taskStarted = [DateTime]::UtcNow
        $taskProcess = Start-Process -FilePath $Executable -ArgumentList $taskQuoted -WorkingDirectory $taskRoot -WindowStyle Hidden -PassThru `
            -RedirectStandardOutput (Join-Path $taskOutput "$taskName.stdout.log") -RedirectStandardError (Join-Path $taskOutput "$taskName.stderr.log")
        $taskProcess.WaitForExit()
        if ($taskProcess.ExitCode -ne 0) { throw "$taskName failed: $($taskProcess.ExitCode)" }
        if ((Get-Item -LiteralPath $taskPng).LastWriteTimeUtc -lt $taskStarted) { throw "$taskName has a stale capture" }
        if ((Get-FileHash -LiteralPath $taskProfilePath).Hash -ne $taskBefore) { throw "$taskName modified its fixture profile" }
        $taskReport = Get-Content -LiteralPath ([IO.Path]::ChangeExtension($taskPng,'.json')) -Raw | ConvertFrom-Json
        if ($taskName.StartsWith('rotate-')) {
            $taskInput = $taskReport.ui_interaction
            if (-not $taskInput.gameplay_elapsed_unchanged -or $null -ne $taskInput.command) { throw 'Preview advanced gameplay' }
            $taskTravel = 0.0
            $taskPrevious = [double]$taskInput.initial_rotation
            foreach ($taskSample in $taskInput.samples) {
                $taskDelta = [double]$taskSample.rotation - $taskPrevious
                if ($taskDelta -gt [Math]::PI) { $taskDelta -= 2*[Math]::PI }
                if ($taskDelta -lt -[Math]::PI) { $taskDelta += 2*[Math]::PI }
                $taskTravel += $taskDelta
                $taskPrevious = [double]$taskSample.rotation
            }
            $taskExpected = if ($taskName -eq 'rotate-left') { -3.6 } else { 3.6 }
            if ([Math]::Abs($taskTravel - $taskExpected) -gt 0.03) { throw "$taskName incorrect held travel: $taskTravel" }
            $taskRest = @($taskInput.samples | Where-Object { $_.frame -ge 125 } | ForEach-Object { $_.rotation } | Select-Object -Unique)
            if ($taskRest.Count -ne 1) { throw "$taskName moved after release" }
        }
        $taskResults += @{name=$taskName; png=$taskPng; profile_unchanged=$true; ui_interaction=$taskReport.ui_interaction; fixture=$taskReport.fixture}
        Write-Output "$taskName passed"
    }
    @{scope='Native headless GPU; real egui injected hold/release and synthetic source-effect states; no OS input or listening acceptance'; executable_sha256=(Get-FileHash -LiteralPath $Executable).Hash.ToLowerInvariant(); cases=$taskResults} |
        ConvertTo-Json -Depth 12 | Set-Content -LiteralPath (Join-Path $taskOutput 'report.json') -Encoding utf8
} finally { $env:MYTH_WOW_BASE_DATA = $taskOldBase }
