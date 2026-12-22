@echo off
rem ASCIIfy portable installer wrapper: no administrator rights required.
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0Install.ps1" %*
if errorlevel 1 pause
