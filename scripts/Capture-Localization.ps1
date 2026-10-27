[CmdletBinding()]
param(
    [string]$Data = 'Data',
    [string]$Output = 'artifacts\architecture-refactor\gpu-final',
    [ValidatePattern('^\d+x\d+$')][string]$Size = '1280x720'
)
$ErrorActionPreference = 'Stop'
$taskRoot = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$taskExe = Join-Path $taskRoot 'target\release\myth-survivors.exe'
if (-not (Test-Path -LiteralPath $taskExe -PathType Leaf)) { throw 'Build the current release client first.' }
$taskOutput = if ([IO.Path]::IsPathRooted($Output)) { $Output } else { Join-Path $taskRoot $Output }
New-Item -ItemType Directory -Path $taskOutput -Force | Out-Null
$taskHash = (Get-FileHash -LiteralPath $taskExe -Algorithm SHA256).Hash
$taskCases = @(
    foreach ($taskLocale in @('zh-CN', 'en-US')) {
        foreach ($taskKind in @('menu', 'upgrade', 'equipment', 'talents', 'pause')) {
            # Upgrade capture stops at a real core offer; zero seconds cannot reach it.
            @{ locale=$taskLocale; kind=$taskKind; region='elwynn'; class='mage'; seconds=120 }
        }
    }
    foreach ($taskRegion in @('sm', 'naxx')) {
        @{ locale='zh-CN'; kind='ready'; region=$taskRegion; class='priest'; seconds=0 }
    }
)
$taskRows = [Collections.Generic.List[object]]::new()
Push-Location $taskRoot
try {
    foreach ($taskCase in $taskCases) {
        $taskName = "$($taskCase.locale)-$($taskCase.kind)-$($taskCase.region)"
        $taskImage = Join-Path $taskOutput "$taskName.png"
        Write-Output "Localization capture: $taskName"
        & $taskExe --data $Data --locale $taskCase.locale --class $taskCase.class --region $taskCase.region `
            --audio false --profile-dir (Join-Path $taskOutput 'profile') --size $Size `
            --capture-seconds $taskCase.seconds --capture-ui $taskCase.kind --capture $taskImage `
            *> (Join-Path $taskOutput "$taskName.log")
        $taskCode = $LASTEXITCODE
        $taskMetaPath = [IO.Path]::ChangeExtension($taskImage, '.json')
        $taskOk = $false
        $taskMissing = $null
        $taskFallbacks = $null
        if ($taskCode -eq 0 -and (Test-Path -LiteralPath $taskMetaPath -PathType Leaf)) {
            $taskMeta = Get-Content -LiteralPath $taskMetaPath -Raw -Encoding UTF8 | ConvertFrom-Json
            $taskOk = $taskMeta.scene.hero_loaded -and -not $taskMeta.scene.load_error `
                -and @($taskMeta.benilla.ui.script_errors).Count -eq 0 `
                -and $taskMeta.survivors_ui.localization.selected_locale -eq $taskCase.locale `
                -and $taskMeta.survivors_ui.localization.runtime_missing -eq 0
            $taskMissing = $taskMeta.survivors_ui.localization.runtime_missing
            $taskFallbacks = $taskMeta.survivors_ui.content_names.fallback_lookups
        }
        $taskRows.Add([ordered]@{ name=$taskName; exit_code=$taskCode; scene_and_locale_ok=$taskOk;
            png=(Test-Path -LiteralPath $taskImage -PathType Leaf); catalog_missing=$taskMissing;
            content_fallbacks=$taskFallbacks })
    }
} finally { Pop-Location }
$taskPassed = @($taskRows | Where-Object { $_.exit_code -ne 0 -or -not $_.png -or -not $_.scene_and_locale_ok }).Count -eq 0
[ordered]@{ passed=$taskPassed; exe_sha256=$taskHash;
    layer='Headless final-surface GPU captures with explicit locale; no OS input or full-translation claim';
    missing_policy='Required catalog misses must be zero; separately recorded legacy content-name fallbacks are allowed and remain migration work';
    cases=$taskRows } | ConvertTo-Json -Depth 8 `
    | Set-Content -LiteralPath (Join-Path $taskOutput 'validation.json') -Encoding UTF8
if (-not $taskPassed) { throw 'Some localization captures failed; inspect the per-case logs.' }
