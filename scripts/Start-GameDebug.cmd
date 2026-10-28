@echo off
rem Optional command-line launcher; players use the root game shortcut.
powershell.exe -NoProfile -File "%~dp0Start-Game.ps1" %*
if errorlevel 1 pause
