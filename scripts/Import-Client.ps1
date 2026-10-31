[CmdletBinding()]
param([string]$Data = (Join-Path $PSScriptRoot '../Data'))
$ErrorActionPreference = 'Stop'
$taskRoot = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
Push-Location -LiteralPath $taskRoot
try {
    Write-Output 'Optional offline GLB diagnostic export. The game reads MPQs directly and does not use these files.'
    & cargo build --release --locked -p wow_assets_tool --bin wow_assets_tool
    if ($LASTEXITCODE -ne 0) { throw "Cargo failed: $LASTEXITCODE" }
    & .\target\release\wow_assets_tool.exe --data $Data --out cache/original-client --region-half 512
    if ($LASTEXITCODE -ne 0) { throw "Import failed: $LASTEXITCODE" }
}
finally { Pop-Location }
