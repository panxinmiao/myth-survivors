[CmdletBinding()]
param(
    [string]$ReferenceData = $env:MYTH_SURVIVORS_REFERENCE_DATA,
    [string]$WowData = $env:MYTH_SURVIVORS_WOW_DATA,
    [string]$StormLib = $env:MYTH_SURVIVORS_STORMLIB,
    [string]$Output = '',
    [string]$WorkDirectory = '',
    [string]$RequiredPaths = '',
    [switch]$Replace,
    [switch]$Offline
)
$ErrorActionPreference = 'Stop'
$taskRoot = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
if (-not $ReferenceData -or -not $WowData -or -not $StormLib) {
    throw 'Supply -ReferenceData, -WowData and -StormLib, or set MYTH_SURVIVORS_REFERENCE_DATA, MYTH_SURVIVORS_WOW_DATA and MYTH_SURVIVORS_STORMLIB.'
}
if (-not (Test-Path -LiteralPath $StormLib -PathType Leaf)) { throw "StormLib not found: $StormLib" }
$StormLib = (Resolve-Path -LiteralPath $StormLib).Path
$ReferenceData = (Resolve-Path -LiteralPath $ReferenceData).Path
$WowData = (Resolve-Path -LiteralPath $WowData).Path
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
    $taskBuildArgs = @('build', '--release', '--locked', '-p', 'wow_assets_tool', '--bin', 'asset_scan', '--bin', 'asset_verify')
    if ($Offline) { $taskBuildArgs += '--offline' }
    & cargo @taskBuildArgs
    if ($LASTEXITCODE -ne 0) { throw 'Asset tools build failed.' }
    $taskMetadata = & cargo metadata --no-deps --format-version 1 --locked
    if ($LASTEXITCODE -ne 0) { throw 'Could not locate the compiled asset tools.' }
    $taskTarget = ($taskMetadata | ConvertFrom-Json).target_directory
    $taskScan = Join-Path $WorkDirectory 'scan.json'
    $taskArguments = @('--reference', $ReferenceData, '--wow', $WowData, '--output', $taskScan, '--staging', (Join-Path $WorkDirectory 'staging'))
    if ($RequiredPaths) { $taskArguments += @('--requests', $RequiredPaths) }
    & (Join-Path $taskTarget 'release\asset_scan.exe') @taskArguments
    if ($LASTEXITCODE -ne 0) { throw 'Asset scan found required missing or invalid files; see scan.json.' }
    $taskPackArguments = @((Join-Path $PSScriptRoot 'pack_assets.py'), '--scan', $taskScan, '--output', $Output, '--stormlib', $StormLib, '--verifier', (Join-Path $taskTarget 'release\asset_verify.exe'))
    if ($Replace) { $taskPackArguments += '--replace' }
    & python @taskPackArguments
    if ($LASTEXITCODE -ne 0) { throw 'Asset build failed; inspect the packer error for publication status. Unverified MPQ output is never published.' }
}
finally { Pop-Location }
