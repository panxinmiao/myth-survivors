[CmdletBinding()]
param(
    [switch]$Offline,
    [string]$BindgenPath = '',
    [string]$OutputDirectory = '',
    [string]$Features = '',
    [string]$AssetReadSets = ''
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
$taskTarget = if ($env:CARGO_TARGET_DIR) {
    [IO.Path]::GetFullPath([IO.Path]::Combine($taskRoot, $env:CARGO_TARGET_DIR))
} else {
    Join-Path $taskRoot 'target'
}
# Rust's atomic output renames must use the physical volume of a redirected
# target. Preserve the repo path for readers while Cargo writes to its real root.
$taskWasmTarget = Join-Path $taskTarget 'wasm32-unknown-unknown'
if (Test-Path -LiteralPath $taskWasmTarget) {
    $taskWasmTargetItem = Get-Item -LiteralPath $taskWasmTarget
    if ($taskWasmTargetItem.LinkType -in @('Junction', 'SymbolicLink')) {
        $taskPhysicalTarget = [IO.Path]::GetFullPath(@($taskWasmTargetItem.Target)[0])
        if ((Split-Path -Leaf $taskPhysicalTarget) -ne 'wasm32-unknown-unknown') {
            throw 'Redirected WASM target must retain its target-triple directory name.'
        }
        $taskTarget = Split-Path -Parent $taskPhysicalTarget
    }
}
$taskWasm = Join-Path $taskTarget 'wasm32-unknown-unknown\release\survivors_client.wasm'
$taskDist = if ($OutputDirectory) { [IO.Path]::GetFullPath($OutputDirectory) } else { Join-Path $taskRoot 'web\dist' }
Push-Location -LiteralPath $taskRoot
try {
    $taskArgs = @('build', '--release', '--locked', '--target', 'wasm32-unknown-unknown', '--target-dir', $taskTarget, '-p', 'survivors_client', '--lib')
    if ($Features) { $taskArgs += @('--features', $Features) }
    if ($Offline) { $taskArgs += '--offline' }
    & cargo @taskArgs
    if ($LASTEXITCODE -ne 0) { throw 'Web/WASM client build failed.' }
    $dependencies = & (Join-Path $PSScriptRoot 'Get-GameDependencyPaths.ps1') -Target 'wasm32-unknown-unknown' -Offline:$Offline
    $taskSharedRuntime = Join-Path $dependencies.Menilla 'web/runtime'
    New-Item -ItemType Directory -Force -Path $taskDist | Out-Null
    & $BindgenPath --target web --out-name myth_survivors --out-dir $taskDist $taskWasm
    if ($LASTEXITCODE -ne 0) { throw 'wasm-bindgen generation failed.' }
    foreach ($taskName in @('index.html', 'boot.js', 'wasm-api.js')) {
        Copy-Item -LiteralPath (Join-Path $taskRoot "web\$taskName") -Destination (Join-Path $taskDist $taskName) -Force
    }
    # CDN preparation may enrich the existing hints with bounded immutable
    # bundles. Ordinary local builds retain the same per-file fallback path.
    $taskReadSets = if ($AssetReadSets) { [IO.Path]::GetFullPath($AssetReadSets) } else { Join-Path $taskRoot 'web\asset-readsets.json' }
    $taskReadSetsValue = Get-Content -LiteralPath $taskReadSets -Raw | ConvertFrom-Json
    if ($taskReadSetsValue.schema_version -ne 1 -or $taskReadSetsValue.asset_version -notmatch '^[a-f0-9]{64}$') { throw 'Invalid published asset read-set manifest.' }
    Copy-Item -LiteralPath $taskReadSets -Destination (Join-Path $taskDist 'asset-readsets.json') -Force
    foreach ($taskName in @('audio-bridge.js', 'audio-worklet.js', 'audio-worker.js', 'audio-decode-worker.js', 'asset-worker.js', 'asset-bridge.js', 'asset-prefetch.js')) {
        Copy-Item -LiteralPath (Join-Path $taskSharedRuntime $taskName) -Destination (Join-Path $taskDist $taskName) -Force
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
    # All module-relative imports, Worker URLs and worklet URLs inherit this
    # virtual release directory. No brittle source rewriting of JS imports is
    # needed; the host only serves a matching, hash-verified release snapshot.
    $taskReleaseFiles = [ordered]@{}
    [string[]]$taskReleasePaths = Get-ChildItem -LiteralPath $taskDist -File -Recurse |
        ForEach-Object { $_.FullName.Substring($taskDist.Length + 1).Replace('\', '/') } |
        Where-Object { $_ -ne 'release-manifest.json' }
    [Array]::Sort($taskReleasePaths, [StringComparer]::Ordinal)
    $taskReleaseIdentity = [Text.StringBuilder]::new()
    foreach ($taskRelative in $taskReleasePaths) {
        $taskReleasePath = Join-Path $taskDist $taskRelative
        $taskFileHash = (Get-FileHash -LiteralPath $taskReleasePath -Algorithm SHA256).Hash.ToLowerInvariant()
        $taskFileSize = (Get-Item -LiteralPath $taskReleasePath).Length
        $taskReleaseFiles[$taskRelative] = [ordered]@{ sha256 = $taskFileHash; size = $taskFileSize }
        # index contains the release URL. Exclude it from the ID to avoid a
        # recursive hash; its final bytes are still verified by the manifest.
        if ($taskRelative -ne 'index.html') {
            [void]$taskReleaseIdentity.Append("$taskRelative`t$taskFileHash`t$taskFileSize`n")
        }
    }
    $taskHasher = [Security.Cryptography.SHA256]::Create()
    try {
        $taskReleaseId = [BitConverter]::ToString($taskHasher.ComputeHash([Text.Encoding]::UTF8.GetBytes($taskReleaseIdentity.ToString()))).Replace('-', '').ToLowerInvariant()
    } finally { $taskHasher.Dispose() }
    $taskIndexPath = Join-Path $taskDist 'index.html'
    $taskIndex = [IO.File]::ReadAllText($taskIndexPath)
    if (-not $taskIndex.Contains('./boot.js')) { throw 'The HTML entry no longer contains the expected boot.js reference.' }
    $taskIndex = $taskIndex.Replace('./boot.js', "./releases/$taskReleaseId/boot.js").Replace('./favicon.png', "./releases/$taskReleaseId/favicon.png")
    [IO.File]::WriteAllText($taskIndexPath, $taskIndex, [Text.UTF8Encoding]::new($false))
    $taskReleaseFiles['index.html'] = [ordered]@{
        sha256 = (Get-FileHash -LiteralPath $taskIndexPath -Algorithm SHA256).Hash.ToLowerInvariant()
        size = (Get-Item -LiteralPath $taskIndexPath).Length
    }
    $taskReleaseManifest = [ordered]@{ schema_version = 1; release = $taskReleaseId; files = $taskReleaseFiles }
    [IO.File]::WriteAllText((Join-Path $taskDist 'release-manifest.json'), ($taskReleaseManifest | ConvertTo-Json -Depth 8), [Text.UTF8Encoding]::new($false))
    Write-Output "Web build ready: $taskDist"
    Write-Output "Verified static release: $taskReleaseId"
    Write-Output 'Run scripts/Start-Web.ps1 to serve the independently built asset MPQ.'
}
finally { Pop-Location }
