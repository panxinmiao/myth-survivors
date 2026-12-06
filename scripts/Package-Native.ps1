param(
    [Parameter(Mandatory=$true)][string]$ExpectedExeSha256,
    [Parameter(Mandatory=$true)][string]$ExpectedBundleSha256,
    [string]$Executable,
    [string]$Bundle,
    [string]$OutputDirectory,
    [string]$SourceCommit,
    [string]$RuntimeDll='C:\Program Files (x86)\Microsoft Visual Studio\2019\BuildTools\VC\Redist\MSVC\14.29.30133\x64\Microsoft.VC142.CRT\vcruntime140.dll',
    [string]$CargoHome=$env:CARGO_HOME,
    [string]$RustCopyright
)
$ErrorActionPreference='Stop'
$gameRoot=[IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
if(-not $CargoHome){$CargoHome=Join-Path ([Environment]::GetFolderPath('UserProfile')) '.cargo'}
if(-not $Executable){$Executable=Join-Path $gameRoot 'target\release\myth-survivors.exe'}
if(-not $Bundle){$Bundle=Join-Path $gameRoot 'assets\packs\myth-survivors.mpq'}
if(-not $SourceCommit){$SourceCommit=(& git -C $gameRoot rev-parse HEAD).Trim()}
if(-not $OutputDirectory){
    $OutputDirectory=Join-Path $gameRoot ('out\releases\myth-survivors-'+(Get-Date -Format yyyyMMdd)+'-'+$SourceCommit.Substring(0,7)+'-windows-x64')
}
$OutputDirectory=[IO.Path]::GetFullPath($OutputDirectory)
$archive=$OutputDirectory+'.zip'
if((Test-Path -LiteralPath $OutputDirectory) -or (Test-Path -LiteralPath $archive)){
    throw 'Release directory/archive already exists; choose a new output path. Existing releases are never overwritten.'
}
foreach($entry in @(@($Executable,$ExpectedExeSha256),@($Bundle,$ExpectedBundleSha256))){
    $actual=(Get-FileHash -LiteralPath $entry[0] -Algorithm SHA256).Hash
    if($actual -ne $entry[1]){throw "Accepted source SHA256 differs: $($entry[0])"}
}
if(-not (Test-Path -LiteralPath $RuntimeDll -PathType Leaf)){throw 'Supply the x64 app-local VC redistributable vcruntime140.dll via -RuntimeDll.'}
if(-not $RustCopyright){
    $rustSysroot=(& rustc +1.98.1 --print sysroot).Trim()
    if($LASTEXITCODE -ne 0){throw 'Cannot locate the accepted Rust standard-library notices; supply -RustCopyright.'}
    $RustCopyright=Join-Path $rustSysroot 'share\doc\rust\COPYRIGHT-library.html'
}
if(-not (Test-Path -LiteralPath $RustCopyright -PathType Leaf)){throw 'Rust standard-library copyright/license notice file is missing.'}
New-Item -ItemType Directory -Path (Join-Path $OutputDirectory 'bin'),(Join-Path $OutputDirectory 'licenses') -Force | Out-Null
Copy-Item -LiteralPath $RustCopyright -Destination (Join-Path $OutputDirectory 'licenses\Rust-COPYRIGHT-library.html')
Copy-Item -LiteralPath $Executable -Destination (Join-Path $OutputDirectory 'bin\myth-survivors.exe')
Copy-Item -LiteralPath $Bundle -Destination (Join-Path $OutputDirectory 'myth-survivors.mpq')
Copy-Item -LiteralPath $RuntimeDll -Destination (Join-Path $OutputDirectory 'bin\vcruntime140.dll')
$launcher=@'
@echo off
setlocal
"%~dp0bin\myth-survivors.exe" --data "%~dp0myth-survivors.mpq" --profile-dir "%~dp0profile" %*
exit /b %errorlevel%
'@
[IO.File]::WriteAllText((Join-Path $OutputDirectory 'Start-Game.cmd'),($launcher -replace "`r?`n","`r`n")+"`r`n",[Text.Encoding]::ASCII)
$readme=@'
Myth Survivors — Windows x64

Extract the complete ZIP to a writable folder, then double-click Start-Game.cmd.
Do not run from inside the ZIP or move bin/myth-survivors.exe out of the folder.
Start-Game.cmd is the supported entry point; it works from any working directory.
It passes the adjacent standalone MPQ and a separate profile/ directory explicitly.
The first launch creates its own profile/settings. No existing player saves are included.
Back up profile/ before replacing or deleting this folder. Saves are not the Web profile.

Requirements: Windows 10/11 x64, a current graphics driver supporting the game's
wgpu D3D12/Vulkan renderer, and normal Windows audio support. The app-local VC
runtime is included. Chinese menus use Windows Microsoft YaHei or SimHei when
available; those Microsoft fonts are not redistributed in this package. English
can be selected with: Start-Game.cmd --locale en-US
Original FrameXML fonts and world/character/audio resources are in the MPQ.
Shaders and the engine's internal renderer data are compiled into the EXE.
No Rust, browser, asset server, WoW installation or development checkout is needed.

Controls and settings are shown in the game. Common bindings: WASD movement,
right mouse look, C character, N talents, Tab target, Esc pause/menu.

release.json identifies the accepted binary/source/assets. checksums.sha256 lists
the packaged payloads; file-manifest.json records their sizes and hashes.
licenses/ contains source dependency notices. WoW-derived MPQ art/audio/fonts
retain their original rights; the software's MIT/Apache licenses do not relicense
that content. This archive is a prepared local distribution, not an online upload.
'@
[IO.File]::WriteAllText((Join-Path $OutputDirectory 'README.txt'),$readme,[Text.UTF8Encoding]::new($false))
$identity=[ordered]@{
    format='myth-survivors-native-release-v1';platform='windows-x64';source_commit=$SourceCommit
    provider_commit=(Get-Content -LiteralPath (Join-Path $gameRoot 'MENILLA.lock.json') -Raw | ConvertFrom-Json).provider_commit
    executable_sha256=$ExpectedExeSha256.ToLowerInvariant();bundle_sha256=$ExpectedBundleSha256.ToLowerInvariant()
    entry_point='Start-Game.cmd';profile='profile/ (created on first launch; not shipped)'
    vc_runtime_version=(Get-Item -LiteralPath $RuntimeDll).VersionInfo.FileVersion
    proof='Packaging identity only; isolated package acceptance is recorded outside the archive.'
}
[IO.File]::WriteAllText((Join-Path $OutputDirectory 'release.json'),($identity | ConvertTo-Json -Depth 5),[Text.UTF8Encoding]::new($false))
$finish=@'
import pathlib,sys,tomllib,shutil,json,hashlib,zipfile
root,out,cargo=map(pathlib.Path,sys.argv[1:4]); licenses=out/'licenses'
provider_pin=json.loads((root/'MENILLA.lock.json').read_text(encoding='utf-8-sig'))
provider=(root/provider_pin['provider_path']).resolve()
workspace=tomllib.loads((root/'Cargo.toml').read_text(encoding='utf-8'))
engine=(root/workspace['workspace']['dependencies']['myth']['path']).resolve()
def copy_notice(src,dest):
    if src.is_file():
        dest.parent.mkdir(parents=True,exist_ok=True);shutil.copy2(src,dest)
for name,base in [('game',root),('menilla',provider),('myth-engine',engine),('kira',provider/'third_party/kira')]:
    for src in base.glob('LICENSE*'):copy_notice(src,licenses/name/src.name)
copy_notice(provider/'crates/menilla-movement/LICENSE-AVIAN-MIT',licenses/'menilla/LICENSE-AVIAN-MIT')
for name in ['internal','ltc']:
    copy_notice(engine/f'crates/myth_render/assets/{name}/LICENSE.txt',licenses/f'renderer-{name}/LICENSE.txt')
(licenses/'Microsoft-VCRT-NOTICE.txt').write_text('Microsoft Visual C++ Runtime vcruntime140.dll\nApp-local x64 DLL from the installed Visual Studio VC/Redist directory.\nMicrosoft component; not covered by the game MIT/Apache licenses.\nRuntime terms: https://visualstudio.microsoft.com/license-terms/vs2019-cruntime/\nWindows/UCRT/graphics-driver components are supplied by Windows and the installed driver.\n',encoding='utf-8')
lock=tomllib.loads((root/'Cargo.lock').read_text(encoding='utf-8')); cache=list((cargo/'registry/src').glob('*')); inventory=[]
for package in lock['package']:
    if not package.get('source','').startswith('registry+'):continue
    key=f"{package['name']}-{package['version']}"; source=next((p/key for p in cache if (p/key).is_dir()),None)
    if source is None:continue
    names=[]
    for src in source.iterdir():
        if src.is_file() and src.name.upper().startswith(('LICENSE','COPYING','NOTICE','COPYRIGHT')):
            copy_notice(src,licenses/'rust'/key/src.name);names.append(src.name)
        elif src.is_dir() and src.name.lower() in ('licenses','license'):
            for item in src.rglob('*'):
                if item.is_file():copy_notice(item,licenses/'rust'/key/item.relative_to(source));names.append(item.relative_to(source).as_posix())
    if names:inventory.append({'crate':package['name'],'version':package['version'],'notices':sorted(names)})
(licenses/'rust-lock-notices.json').write_text(json.dumps({'scope':'Available cached license/notice texts for Cargo.lock registry packages; conservative lockfile inventory includes optional and test packages, not a claim that every listed crate is linked.','packages':inventory},indent=2),encoding='utf-8')
def digest(p):
    h=hashlib.sha256()
    with p.open('rb') as f:
        for chunk in iter(lambda:f.read(4*1024*1024),b''):h.update(chunk)
    return h.hexdigest()
files=[]
for p in sorted(out.rglob('*')):
    if p.is_file():files.append({'path':p.relative_to(out).as_posix(),'bytes':p.stat().st_size,'sha256':digest(p)})
(out/'file-manifest.json').write_text(json.dumps({'format':'myth-native-payload-v1','files':files},indent=2),encoding='utf-8')
files.append({'path':'file-manifest.json','bytes':(out/'file-manifest.json').stat().st_size,'sha256':digest(out/'file-manifest.json')})
(out/'checksums.sha256').write_text(''.join(f"{x['sha256']}  {x['path']}\n" for x in files),encoding='utf-8')
archive=pathlib.Path(str(out)+'.zip')
with zipfile.ZipFile(archive,'w',allowZip64=True,strict_timestamps=False) as z:
    for p in sorted(out.rglob('*')):
        if p.is_file():z.write(p,out.name+'/'+p.relative_to(out).as_posix(),compress_type=zipfile.ZIP_STORED if p.suffix.lower()=='.mpq' else zipfile.ZIP_DEFLATED,compresslevel=6)
result={'archive':str(archive),'bytes':archive.stat().st_size,'sha256':digest(archive),'files':sum(1 for p in out.rglob('*') if p.is_file()),'uncompressed_bytes':sum(p.stat().st_size for p in out.rglob('*') if p.is_file())}
archive.with_suffix('.zip.sha256').write_text(result['sha256']+'  '+archive.name+'\n',encoding='ascii')
archive.with_suffix('.package.json').write_text(json.dumps(result,indent=2),encoding='utf-8');print(json.dumps(result))
'@
& python -c $finish $gameRoot $OutputDirectory $CargoHome
if($LASTEXITCODE -ne 0){throw 'Release assembly failed; partial output retained for diagnosis.'}
