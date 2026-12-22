[CmdletBinding()]
param(
    [string]$InstallDir = (Join-Path $env:LOCALAPPDATA 'Programs\ASCIIfy'),
    [switch]$NoShortcut,
    [switch]$NoLaunch
)

$ErrorActionPreference = 'Stop'
$source = $PSScriptRoot
$packageExe = Join-Path $source 'asciify.exe'
if (-not (Test-Path -LiteralPath $packageExe -PathType Leaf)) {
    throw "asciify.exe не найден рядом с Install.ps1: $source"
}
$targetExe = Join-Path $InstallDir 'asciify.exe'
$running = Get-Process -Name asciify -ErrorAction SilentlyContinue |
    Where-Object { $_.Path -and ($_.Path -ieq $targetExe) }
if ($running) {
    throw "ASCIIfy из этой папки уже запущен. Нажмите «Выход» в трее и повторите установку."
}

New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
Copy-Item -Path (Join-Path $source '*') -Destination $InstallDir -Recurse -Force

if (-not $NoShortcut) {
    $programs = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs'
    New-Item -ItemType Directory -Force -Path $programs | Out-Null
    $shell = New-Object -ComObject WScript.Shell
    $shortcut = $shell.CreateShortcut((Join-Path $programs 'ASCIIfy.lnk'))
    $shortcut.TargetPath = $targetExe
    $shortcut.WorkingDirectory = $InstallDir
    $shortcut.IconLocation = (Join-Path $InstallDir 'assets\asciify-silver.ico') + ',0'
    $shortcut.Description = 'ASCIIfy — живые ASCII-обои'
    $shortcut.Save()
    Write-Host "Ярлык создан в меню «Пуск»."
}

Write-Host "ASCIIfy установлен в: $InstallDir"
Write-Host "Настройки и профили: $env:APPDATA\ASCIIfy\settings.toml"
Write-Host "Автозапуск включает сама ASCIIfy (переключатель в окне). Права администратора не нужны."
if (-not $NoLaunch) {
    Start-Process -FilePath $targetExe -WorkingDirectory $InstallDir
}
