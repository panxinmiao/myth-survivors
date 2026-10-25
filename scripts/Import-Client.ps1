[CmdletBinding()]
param([string]$Data = (Join-Path $PSScriptRoot '../Data'))
$ErrorActionPreference = 'Stop'
$taskRoot = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
Push-Location -LiteralPath $taskRoot
try {
    & cargo build --release --locked --workspace
    if ($LASTEXITCODE -ne 0) { throw "Cargo failed: $LASTEXITCODE" }
    & .\target\release\wow_import.exe --data $Data --out cache/original-client --region-half 512
    if ($LASTEXITCODE -ne 0) { throw "Import failed: $LASTEXITCODE" }
    & .\target\release\myth-survivors.exe --data $Data --inspect portrait --capture cache/original-client/ui/portrait.png --size 640x640
    if ($LASTEXITCODE -ne 0) { throw "Portrait render failed: $LASTEXITCODE" }
}
finally { Pop-Location }
