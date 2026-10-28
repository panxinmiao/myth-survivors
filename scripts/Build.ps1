$ErrorActionPreference = 'Stop'
$taskRoot = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
Push-Location -LiteralPath $taskRoot
try {
    & cargo build --release --locked --workspace
    if ($LASTEXITCODE -ne 0) { throw "Cargo failed: $LASTEXITCODE" }
    if ($env:OS -eq 'Windows_NT') { & (Join-Path $PSScriptRoot 'Create-GameShortcut.ps1') }
}
finally { Pop-Location }
