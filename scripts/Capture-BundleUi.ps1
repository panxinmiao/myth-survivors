[CmdletBinding()]
param(
    [string]$Data = '',
    [string]$Output = 'artifacts\asset-pipeline\ui-final'
)
$ErrorActionPreference = 'Stop'
$taskRoot = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
if (-not $Data) { $Data = Join-Path $taskRoot 'assets\packs\myth-survivors.mpq' }
$taskExe = Join-Path $taskRoot 'target\release\myth-survivors.exe'
$taskOutput = if ([IO.Path]::IsPathRooted($Output)) { $Output } else { Join-Path $taskRoot $Output }
New-Item -ItemType Directory -Force -Path $taskOutput | Out-Null
$taskOldBase = $env:MYTH_WOW_BASE_DATA
$env:MYTH_WOW_BASE_DATA = Join-Path $taskOutput 'forbidden-external-source'
$taskRows = [Collections.Generic.List[object]]::new()
Push-Location -LiteralPath $taskRoot
try {
    foreach ($taskSize in @('1600x900', '960x640')) {
        foreach ($taskKind in @('menu', 'options', 'armory', 'talents')) {
            foreach ($taskTime in @(0, 0.15)) {
                $taskName = "$taskKind-$taskSize-$taskTime"
                $taskImage = Join-Path $taskOutput "$taskName.png"
                Write-Output "Bundle UI: $taskName"
                & $taskExe --data $Data --capture $taskImage --capture-ui $taskKind --capture-ui-time $taskTime `
                    --capture-seconds 0 --size $taskSize --audio false --profile-dir (Join-Path $taskOutput 'isolated-profile') `
                    *> (Join-Path $taskOutput "$taskName.log")
                $taskCode = $LASTEXITCODE
                $taskOk = $false
                $taskMetaPath = [IO.Path]::ChangeExtension($taskImage, '.json')
                if ($taskCode -eq 0 -and (Test-Path -LiteralPath $taskMetaPath)) {
                    $taskMeta = Get-Content -LiteralPath $taskMetaPath -Raw -Encoding UTF8 | ConvertFrom-Json
                    $taskSnapshot = $taskMeta.native_assets.snapshot
                    $taskOk = $taskMeta.scene.hero_loaded -and -not $taskMeta.scene.load_error `
                        -and @($taskMeta.benilla.ui.script_errors).Count -eq 0 `
                        -and $taskSnapshot.asset_bundle.format -eq 'myth-survivors-mpq-v1' `
                        -and -not $taskSnapshot.asset_bundle.external_fallback `
                        -and $null -eq $taskSnapshot.supplemental_base `
                        -and @($taskSnapshot.archives).Count -eq 1
                }
                $taskRows.Add([ordered]@{ name=$taskName; exit_code=$taskCode; scene_and_bundle_ok=$taskOk; png=(Test-Path -LiteralPath $taskImage) })
            }
        }
    }
}
finally {
    Pop-Location
    $env:MYTH_WOW_BASE_DATA = $taskOldBase
}
$taskPassed = @($taskRows | Where-Object { $_.exit_code -ne 0 -or -not $_.scene_and_bundle_ok -or -not $_.png }).Count -eq 0
[ordered]@{ passed=$taskPassed; layer='Actual final-surface GPU, first/settled page fixtures; egui pointer navigation is covered separately, no OS input claim';
    exe_sha256=(Get-FileHash -LiteralPath $taskExe -Algorithm SHA256).Hash;
    bundle_sha256=(Get-FileHash -LiteralPath $Data -Algorithm SHA256).Hash;
    external_source='Invalid sentinel path; built-bundle marker must suppress external source discovery'; cases=$taskRows } `
    | ConvertTo-Json -Depth 7 | Set-Content -LiteralPath (Join-Path $taskOutput 'validation.json') -Encoding UTF8
if (-not $taskPassed) { throw 'Bundle UI verification failed; inspect per-case logs.' }
