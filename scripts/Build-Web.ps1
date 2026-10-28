[CmdletBinding()]
param(
    [switch]$Offline,
    [string]$BindgenPath = ''
)
$ErrorActionPreference = 'Stop'
$taskRoot = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$taskVersion = '0.2.122'
if (-not $BindgenPath) { $BindgenPath = Join-Path $taskRoot "tools\wasm-bindgen-$taskVersion\wasm-bindgen.exe" }
if (-not (Test-Path -LiteralPath $BindgenPath -PathType Leaf)) { throw 'Matching local wasm-bindgen is missing. Run scripts/Setup-Web.ps1 first.' }
$taskActual = (& $BindgenPath --version | Out-String).Trim()
if ($LASTEXITCODE -ne 0 -or $taskActual -ne "wasm-bindgen $taskVersion") { throw "Expected wasm-bindgen $taskVersion, got $taskActual" }
$taskLock = Get-Content -LiteralPath (Join-Path $taskRoot 'Cargo.lock') -Raw
if ($taskLock -notmatch '(?m)^name = "wasm-bindgen"\r?\nversion = "0\.2\.122"\r?$') { throw 'Cargo.lock does not match the pinned wasm-bindgen CLI.' }
$taskTarget = Join-Path $taskRoot 'target'
$taskWasm = Join-Path $taskTarget 'wasm32-unknown-unknown\release\survivors_client.wasm'
$taskDist = Join-Path $taskRoot 'web\dist'
Push-Location -LiteralPath $taskRoot
try {
    $taskArgs = @('build', '--release', '--locked', '--target', 'wasm32-unknown-unknown', '--target-dir', $taskTarget, '-p', 'survivors_client', '--lib')
    if ($Offline) { $taskArgs += '--offline' }
    & cargo @taskArgs
    if ($LASTEXITCODE -ne 0) { throw 'Web/WASM client build failed.' }
    New-Item -ItemType Directory -Force -Path $taskDist | Out-Null
    & $BindgenPath --target web --out-name myth_survivors --out-dir $taskDist $taskWasm
    if ($LASTEXITCODE -ne 0) { throw 'wasm-bindgen generation failed.' }
    foreach ($taskName in @('index.html', 'boot.js', 'audio-bridge.js', 'audio-worker.js', 'audio-decode-worker.js', 'audio-worklet.js', 'asset-worker.js', 'asset-bridge.js')) {
        Copy-Item -LiteralPath (Join-Path $taskRoot "web\$taskName") -Destination (Join-Path $taskDist $taskName) -Force
    }
    # Keep the optional browser CJK fallback and its license next to the client.
    Copy-Item -LiteralPath (Join-Path $taskRoot 'web\fonts') -Destination $taskDist -Recurse -Force
    Copy-Item -LiteralPath (Join-Path $taskRoot 'crates\survivors_client\resources\app-icon.png') -Destination (Join-Path $taskDist 'favicon.png') -Force
    Copy-Item -LiteralPath (Join-Path $taskRoot 'crates\survivors_client\resources\app-icon.ico') -Destination (Join-Path $taskDist 'favicon.ico') -Force
    $taskManifest = Join-Path $taskRoot 'web\boot-manifest.json'
    if (Test-Path -LiteralPath $taskManifest -PathType Leaf) {
        Copy-Item -LiteralPath $taskManifest -Destination (Join-Path $taskDist 'boot-manifest.json') -Force
    } else {
        # Always replace our own generated manifest, so a prior build's trace
        # cannot accidentally survive after the source manifest was removed.
        [IO.File]::WriteAllText((Join-Path $taskDist 'boot-manifest.json'), '[]', [Text.UTF8Encoding]::new($false))
    }
    Write-Output "Web build ready: $taskDist"
    Write-Output 'Run scripts/Start-Web.ps1 to serve the independently built asset MPQ.'
}
finally { Pop-Location }
