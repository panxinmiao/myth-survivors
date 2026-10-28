[CmdletBinding()]
param()
$ErrorActionPreference = 'Stop'
$taskRoot = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$taskVersion = '0.2.122'
$taskTools = Join-Path $taskRoot 'tools'
$taskInstall = Join-Path $taskTools "wasm-bindgen-$taskVersion"
$taskExe = Join-Path $taskInstall 'wasm-bindgen.exe'
$taskArchiveName = "wasm-bindgen-$taskVersion-x86_64-pc-windows-msvc.tar.gz"
$taskUrl = "https://github.com/wasm-bindgen/wasm-bindgen/releases/download/$taskVersion/$taskArchiveName"
$taskExpectedSha = '03ba3056eb0c2ad2d0d30a0c0edefb590656a1e237596226804abb87b71b77ad'

$taskTargets = @(& rustup target list --installed)
if ($LASTEXITCODE -ne 0) { throw 'Cannot inspect installed Rust targets.' }
if ($taskTargets -notcontains 'wasm32-unknown-unknown') {
    & rustup target add wasm32-unknown-unknown
    if ($LASTEXITCODE -ne 0) { throw 'Cannot install wasm32-unknown-unknown.' }
}
if (Test-Path -LiteralPath $taskExe -PathType Leaf) {
    $taskActual = (& $taskExe --version | Out-String).Trim()
    if ($LASTEXITCODE -ne 0 -or $taskActual -ne "wasm-bindgen $taskVersion") {
        throw "Existing local tool has the wrong version: $taskExe ($taskActual)."
    }
    Write-Output "Ready: $taskExe ($taskActual). Global tools were not changed."
    return
}
if (Test-Path -LiteralPath $taskInstall) { throw "Refusing to overwrite an existing incomplete tool directory: $taskInstall" }
$taskDownloads = Join-Path $taskTools 'downloads'
New-Item -ItemType Directory -Force -Path $taskDownloads | Out-Null
$taskArchive = Join-Path $taskDownloads $taskArchiveName
if (-not (Test-Path -LiteralPath $taskArchive -PathType Leaf)) {
    Invoke-WebRequest -Uri $taskUrl -OutFile $taskArchive
}
$taskSha = (Get-FileHash -LiteralPath $taskArchive -Algorithm SHA256).Hash.ToLowerInvariant()
if ($taskSha -ne $taskExpectedSha) { throw "Official wasm-bindgen archive SHA256 mismatch: expected $taskExpectedSha, got $taskSha. File preserved: $taskArchive" }
New-Item -ItemType Directory -Path $taskInstall | Out-Null
& tar.exe -xzf $taskArchive -C $taskInstall --strip-components=1
if ($LASTEXITCODE -ne 0) { throw "Cannot extract the verified tool archive into $taskInstall" }
$taskActual = (& $taskExe --version | Out-String).Trim()
if ($LASTEXITCODE -ne 0 -or $taskActual -ne "wasm-bindgen $taskVersion") { throw "Extracted tool version mismatch: $taskActual" }
[ordered]@{ version = $taskVersion; url = $taskUrl; sha256 = $taskSha } |
    ConvertTo-Json | Set-Content -LiteralPath (Join-Path $taskInstall 'source.json') -Encoding UTF8
Write-Output "Ready: $taskExe ($taskActual). Global tools were not changed."
