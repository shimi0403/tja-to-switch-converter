@echo off
chcp 65001 >nul
setlocal
cd /d "%~dp0"

if exist "C:\Program Files\PowerShell\7\pwsh.exe" (
    "C:\Program Files\PowerShell\7\pwsh.exe" -NoProfile -ExecutionPolicy Bypass -File "%~dp0tja_to_switch.ps1" %*
) else (
    powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0tja_to_switch.ps1" %*
)
pause
