@echo off
chcp 65001 >nul
setlocal
cd /d "%~dp0"

if exist "C:\Program Files\PowerShell\7\pwsh.exe" (
    start "" "C:\Program Files\PowerShell\7\pwsh.exe" -STA -NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File "%~dp0tja_to_switch_gui.ps1" %*
) else (
    start "" powershell.exe -STA -NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File "%~dp0tja_to_switch_gui.ps1" %*
)
