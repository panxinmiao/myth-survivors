[CmdletBinding()]
param()
$ErrorActionPreference = 'Stop'
$taskRoot = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$taskExe = Join-Path $taskRoot 'target\release\myth-survivors.exe'
if (-not (Test-Path -LiteralPath $taskExe -PathType Leaf)) { throw 'Build the release game first.' }
$taskShell = New-Object -ComObject WScript.Shell
$taskLink = $taskShell.CreateShortcut((Join-Path $taskRoot '启动游戏.lnk'))
$taskLink.TargetPath = $taskExe
$taskLink.WorkingDirectory = $taskRoot
$taskLink.IconLocation = "$taskExe,0"
$taskLink.Description = 'Myth Survivors'
$taskLink.WindowStyle = 1
$taskLink.Save()
Write-Output 'Created 启动游戏.lnk (direct GUI executable, no CMD or PowerShell host).'
