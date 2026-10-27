[CmdletBinding()]
param(
    [string]$Data = 'Data',
    [string]$Output = 'artifacts\all-content\gpu-matrix',
    [ValidatePattern('^\d+x\d+$')][string]$Size = '1280x720'
)
$ErrorActionPreference = 'Stop'
$taskRoot = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$taskExe = Join-Path $taskRoot 'target\release\myth-survivors.exe'
if (-not (Test-Path -LiteralPath $taskExe -PathType Leaf)) { throw 'Build the current release client first.' }
$taskOutput = if ([IO.Path]::IsPathRooted($Output)) { [IO.Path]::GetFullPath($Output) } else { Join-Path $taskRoot $Output }
New-Item -ItemType Directory -Path $taskOutput -Force | Out-Null
$taskCases = @(
    @('mage','elwynn'), @('warrior','duskwood'), @('paladin','wsg'),
    @('hunter','ungoro'), @('rogue','ab'), @('priest','feralas'),
    @('shaman','arena'), @('warlock','sm'), @('druid','av'),
    @('mage','brm'), @('paladin','aq'), @('priest','naxx')
)
$taskRows = @()
Push-Location $taskRoot
try {
    foreach ($taskCase in $taskCases) {
        $taskClass = $taskCase[0]; $taskRegion = $taskCase[1]
        $taskStem = "$taskClass-$taskRegion"
        $taskImage = Join-Path $taskOutput "$taskStem.png"
        $taskLog = Join-Path $taskOutput "$taskStem.log"
        $taskWatch = [Diagnostics.Stopwatch]::StartNew()
        Write-Output "GPU capture: $taskStem"
        $taskArguments = @('--data',$Data,'--class',$taskClass,'--region',$taskRegion,
            '--audio','false','--size',$Size,'--capture-ui','ready','--capture-seconds','0',
            '--profile-dir',(Join-Path $taskOutput 'isolated-profile'),'--capture',$taskImage)
        $ErrorActionPreference = 'Continue'
        & $taskExe @taskArguments *> $taskLog
        $taskExit = $LASTEXITCODE
        $ErrorActionPreference = 'Stop'
        $taskMetadata = [IO.Path]::ChangeExtension($taskImage, '.json')
        $taskSceneOk = $false
        if (Test-Path -LiteralPath $taskMetadata -PathType Leaf) {
            $taskMeta = Get-Content -LiteralPath $taskMetadata -Raw -Encoding UTF8 | ConvertFrom-Json
            $taskSceneOk = $taskMeta.scene.hero_loaded -and $taskMeta.scene.terrain_loaded `
                -and -not $taskMeta.scene.load_error -and @($taskMeta.benilla.ui.script_errors).Count -eq 0
        }
        $taskRows += [ordered]@{ class=$taskClass; region=$taskRegion; exit_code=$taskExit;
            png=(Test-Path -LiteralPath $taskImage -PathType Leaf); scene_ok=$taskSceneOk; seconds=$taskWatch.Elapsed.TotalSeconds }
    }
} finally { Pop-Location }
$taskPassed = @($taskRows | Where-Object { $_.exit_code -ne 0 -or -not $_.png -or -not $_.scene_ok }).Count -eq 0
$taskReport = [ordered]@{
    evidence_layer='Headless GPU final-surface presentation fixtures; no OS input or gameplay win claim'
    exe_sha256=(Get-FileHash -LiteralPath $taskExe -Algorithm SHA256).Hash
    passed=$taskPassed; cases=$taskRows
}
$taskReport | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $taskOutput 'validation.json') -Encoding UTF8
if (-not $taskPassed) { throw 'Some GPU captures failed; inspect validation.json and per-case logs.' }
