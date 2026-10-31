[CmdletBinding()]
param(
    [string]$ReferenceData = $env:MYTH_SURVIVORS_REFERENCE_DATA,
    [string]$WowData = $env:MYTH_SURVIVORS_WOW_DATA,
    [string]$StormLib = $env:MYTH_SURVIVORS_STORMLIB,
    [string]$Output = '',
    [string]$WorkDirectory = '',
    [string]$RequiredPaths = '',
    [switch]$Replace
)
$ErrorActionPreference = 'Stop'
$taskRoot = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
if (-not $Output) { $Output = Join-Path $taskRoot 'assets\packs\myth-survivors.mpq' }
if (-not $WorkDirectory) { $WorkDirectory = Join-Path $taskRoot 'artifacts\asset-pipeline' }
$Output = [IO.Path]::GetFullPath($Output)
$WorkDirectory = [IO.Path]::GetFullPath($WorkDirectory)
foreach ($taskInput in @($ReferenceData, $WowData)) {
    $taskResolved = (Resolve-Path -LiteralPath $taskInput).Path.TrimEnd('\')
    foreach ($taskDestination in @($Output, $WorkDirectory)) {
        if ($taskDestination.Equals($taskResolved, [StringComparison]::OrdinalIgnoreCase) -or
            $taskDestination.StartsWith($taskResolved + '\', [StringComparison]::OrdinalIgnoreCase)) {
            throw 'Asset output and work directory must stay outside source installations.'
        }
    }
}
if ((Test-Path -LiteralPath $Output) -and -not $Replace) { throw 'Generated bundle exists; use -Replace to publish a verified replacement.' }
New-Item -ItemType Directory -Force -Path $WorkDirectory | Out-Null
Push-Location -LiteralPath $taskRoot
try {
    & cargo build --release --offline --locked -p wow_assets_tool --bin asset_scan --bin asset_verify
    if ($LASTEXITCODE -ne 0) { throw 'Asset tools build failed.' }
    $taskScan = Join-Path $WorkDirectory 'scan.json'
    $taskArguments = @('--reference', $ReferenceData, '--wow', $WowData, '--output', $taskScan, '--staging', (Join-Path $WorkDirectory 'staging'))
    if ($RequiredPaths) { $taskArguments += @('--requests', $RequiredPaths) }
    & (Join-Path $taskRoot 'target\release\asset_scan.exe') @taskArguments
    if ($LASTEXITCODE -ne 0) { throw 'Asset scan found required missing or invalid files; see scan.json.' }
    $taskPackArguments = @((Join-Path $PSScriptRoot 'pack_assets.py'), '--scan', $taskScan, '--output', $Output, '--stormlib', $StormLib, '--verifier', (Join-Path $taskRoot 'target\release\asset_verify.exe'))
    if ($Replace) { $taskPackArguments += '--replace' }
    & python @taskPackArguments
    if ($LASTEXITCODE -ne 0) { throw 'Asset build failed; inspect the packer error for publication status. Unverified MPQ output is never published.' }
}
finally { Pop-Location }
