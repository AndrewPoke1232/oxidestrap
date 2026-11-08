@echo off
set "RUSTFLAGS="
powershell.exe -ExecutionPolicy Bypass -File "%~dp0build_all.ps1"
pause
