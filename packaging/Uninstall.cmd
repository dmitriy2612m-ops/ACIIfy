@echo off
rem Runs Uninstall.ps1 from the installation or portable folder.
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0Uninstall.ps1" %*
if errorlevel 1 pause
