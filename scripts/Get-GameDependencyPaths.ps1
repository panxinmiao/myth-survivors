param(
    [Parameter(Mandatory=$true)][string]$Target,
    [switch]$Offline,
    [string]$CargoHome
)
$ErrorActionPreference = 'Stop'
$gameRoot = Join-Path $PSScriptRoot '..'
$cargoArgs = @('metadata', '--format-version', '1', '--locked', '--filter-platform', $Target, '--manifest-path', (Join-Path $gameRoot 'Cargo.toml'))
if ($Offline) { $cargoArgs += '--offline' }
$originalCargoHome = $env:CARGO_HOME
try {
    if ($CargoHome) { $env:CARGO_HOME = $CargoHome }
    $metadata = & cargo @cargoArgs | Out-String
    if ($LASTEXITCODE -ne 0) { throw 'Could not resolve the locked game dependencies.' }
} finally {
    $env:CARGO_HOME = $originalCargoHome
}
$packages = ($metadata | ConvertFrom-Json).packages
$world = @($packages | Where-Object name -eq 'menilla-world')
$engine = @($packages | Where-Object name -eq 'myth-engine')
$renderer = @($packages | Where-Object name -eq 'myth_render')
$pin = Get-Content -LiteralPath (Join-Path $gameRoot 'MENILLA.lock.json') -Raw | ConvertFrom-Json
if ($world.Count -ne 1 -or ($world[0].source -split '#')[-1] -ne $pin.provider_commit) {
    throw 'Cargo resolved a Menilla revision different from MENILLA.lock.json.'
}
if ($engine.Count -ne 1 -or $renderer.Count -ne 1 -or $engine[0].version -ne $pin.myth_engine_version -or $renderer[0].version -ne $pin.myth_engine_version) {
    throw 'Cargo resolved a Myth version different from MENILLA.lock.json.'
}
$worldDirectory = Split-Path -Parent $world[0].manifest_path
[pscustomobject]@{
    Menilla = [IO.Path]::GetFullPath((Join-Path $worldDirectory '../..'))
    Engine = Split-Path -Parent $engine[0].manifest_path
    Renderer = Split-Path -Parent $renderer[0].manifest_path
}
