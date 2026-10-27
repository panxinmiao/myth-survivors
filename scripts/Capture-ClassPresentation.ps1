[CmdletBinding()]
param(
    [string]$Data = 'Data',
    [string]$Output = 'artifacts\all-content\class-presentation',
    [string]$Profiles = 'artifacts\all-content\qa-profiles-current'
)
$ErrorActionPreference = 'Stop'
$taskRoot = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$taskExe = Join-Path $taskRoot 'target\release\myth-survivors.exe'
if (-not (Test-Path -LiteralPath $taskExe -PathType Leaf)) { throw 'Build the current release client first.' }
$taskOutput = if ([IO.Path]::IsPathRooted($Output)) { $Output } else { Join-Path $taskRoot $Output }
$taskProfiles = if ([IO.Path]::IsPathRooted($Profiles)) { $Profiles } else { Join-Path $taskRoot $Profiles }
$taskProfileCases = @(
    @('druid-bear','druid'), @('druid-cat','druid'), @('druid-treants','druid'),
    @('priest-shadow','priest'), @('hunter-wolf','hunter'), @('hunter-wolf-raptor','hunter'),
    @('warlock-imp','warlock'), @('warlock-felhunter','warlock'), @('warlock-voidwalker','warlock'),
    @('warlock-legion','warlock'), @('warlock-infernal-doomguard','warlock'), @('shaman-spirit-wolves','shaman')
)
$taskManifestPath = Join-Path $taskProfiles 'manifest.json'
if (-not (Test-Path -LiteralPath $taskManifestPath -PathType Leaf)) {
    throw 'Generate isolated profiles first: cargo run --release --locked --offline -p survivors_client --example content_qa_profiles -- artifacts/all-content/qa-profiles-current'
}
$taskManifest = Get-Content -LiteralPath $taskManifestPath -Raw -Encoding UTF8 | ConvertFrom-Json
if (-not $taskManifest.all_profiles_legal -or -not $taskManifest.source_counts_all_match) {
    throw 'QA profiles were not validated against the current source counts. Generate a fresh directory.'
}
foreach ($taskCase in $taskProfileCases) {
    $taskAccountPath = Join-Path (Join-Path $taskProfiles $taskCase[0]) 'equipment-v1.json'
    if (-not (Test-Path -LiteralPath $taskAccountPath -PathType Leaf)) { throw "Missing QA profile: $taskAccountPath" }
    $taskAccount = Get-Content -LiteralPath $taskAccountPath -Raw -Encoding UTF8 | ConvertFrom-Json
    $taskEvidence = @($taskManifest.profiles | Where-Object { $_.role -eq $taskCase[0] -and $_.class_key -eq $taskCase[1] })
    if ($taskAccount.format -ne 'myth-survivors-equipment' -or $taskAccount.version -ne 4 `
        -or $taskAccount.qa_fixture.role -ne $taskCase[0] -or $taskEvidence.Count -ne 1) {
        throw "Wrong or unverified QA account for $($taskCase[0])"
    }
}
New-Item -ItemType Directory -Path $taskOutput -Force | Out-Null
$taskRows = [Collections.Generic.List[object]]::new()
function Capture-Presentation([string]$Name, [string]$Layer, [string[]]$Arguments) {
    $taskImage = Join-Path $taskOutput "$Name.png"
    $taskLog = Join-Path $taskOutput "$Name.log"
    Write-Output "Presentation capture: $Name"
    $taskArgs = @('--data',$Data,'--audio','false','--size','1280x720','--region','elwynn',
        '--camera-distance','14','--profile-dir',(Join-Path $taskOutput 'empty-profile')) + $Arguments + @('--capture',$taskImage)
    $ErrorActionPreference = 'Continue'
    & $taskExe @taskArgs *> $taskLog
    $taskExit = $LASTEXITCODE
    $ErrorActionPreference = 'Stop'
    $taskOk = $false
    $taskMetaPath = [IO.Path]::ChangeExtension($taskImage, '.json')
    if (Test-Path -LiteralPath $taskMetaPath -PathType Leaf) {
        $taskMeta = Get-Content -LiteralPath $taskMetaPath -Raw -Encoding UTF8 | ConvertFrom-Json
        $taskOk = $taskMeta.scene.hero_loaded -and -not $taskMeta.scene.load_error `
            -and @($taskMeta.benilla.ui.script_errors).Count -eq 0
    }
    $taskRows.Add([ordered]@{ name=$Name; layer=$Layer; exit_code=$taskExit; scene_ok=$taskOk;
        png=(Test-Path -LiteralPath $taskImage -PathType Leaf) })
}
Push-Location $taskRoot
try {
    foreach ($taskCase in @(
        @('mage','arcane_missiles','0.10'), @('warrior','whirlwind','0.25'),
        @('paladin','consecration','0.5'), @('hunter','auto_shot','0.08'),
        @('rogue','sinister_strike','0.1'), @('priest','sw_pain','0.5'),
        @('shaman','chain_lightning','0.08'), @('warlock','corruption','0.5'),
        @('druid','hurricane','0.5')
    )) {
        Capture-Presentation "fx-$($taskCase[0])-$($taskCase[1])" 'Controlled source FX fixture; no gameplay hit claim' `
            @('--class',$taskCase[0],'--effect',$taskCase[1],'--capture-seconds',$taskCase[2])
    }
    foreach ($taskCase in $taskProfileCases) {
        Capture-Presentation "profile-$($taskCase[0])" 'Real core Start with legal isolated QA talents; artificial XP/unlocks, no OS input' `
            @('--class',$taskCase[1],'--capture-ui','ready','--capture-seconds','0','--profile-dir',(Join-Path $taskProfiles $taskCase[0]))
    }
    foreach ($taskCase in @(@('hunter','menu'),@('rogue','armory'),@('priest','talents'),@('shaman','character'))) {
        Capture-Presentation "ui-$($taskCase[0])-$($taskCase[1])" 'Headless full-surface UI fixture; no OS input' `
            @('--class',$taskCase[0],'--capture-ui',$taskCase[1],'--capture-seconds','0')
    }
    Capture-Presentation 'motion-mage-run-cast' 'Headless shared locomotion and source pose fixture; no OS input' `
        @('--class','mage','--motion-scenario','run-cast','--capture-seconds','1.2')
} finally { Pop-Location }
$taskPassed = @($taskRows | Where-Object { $_.exit_code -ne 0 -or -not $_.scene_ok -or -not $_.png }).Count -eq 0
[ordered]@{ passed=$taskPassed; exe_sha256=(Get-FileHash -LiteralPath $taskExe -Algorithm SHA256).Hash;
    qualification='Separate final-surface GPU, real-core QA profiles and controlled FX evidence; inspect every image'; cases=$taskRows } `
    | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $taskOutput 'validation.json') -Encoding UTF8
if (-not $taskPassed) { throw 'Some captures failed. Inspect the per-case logs and validation.json.' }
