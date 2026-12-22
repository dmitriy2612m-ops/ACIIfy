[CmdletBinding()]
param(
    [string]$InstallDir = $PSScriptRoot,
    [switch]$RemoveSettings,
    [switch]$NoPrompt
)

$ErrorActionPreference = 'Stop'
if (-not $NoPrompt) {
    $answer = Read-Host 'Удалить ASCIIfy из этой папки? Профили и настройки останутся, если не указан -RemoveSettings. [y/N]'
    if ($answer -notmatch '^(?i)y|да|д') {
        Write-Host 'Отменено.'
        exit 0
    }
}

$running = Get-Process -Name asciify -ErrorAction SilentlyContinue
foreach ($process in $running) {
    if ($process.Path -and ($process.Path -like "$InstallDir\*")) {
        Write-Host "Останавливаю ASCIIfy (pid $($process.Id)); worker завершится по разрыву IPC..."
        Stop-Process -Id $process.Id -Force -ErrorAction SilentlyContinue
    }
}
$deadline = (Get-Date).AddSeconds(5)
do {
    $stillRunning = Get-Process -Name asciify -ErrorAction SilentlyContinue |
        Where-Object { $_.Path -and ($_.Path -like "$InstallDir\*") }
    if (-not $stillRunning) { break }
    Start-Sleep -Milliseconds 200
} while ((Get-Date) -lt $deadline)

$shortcut = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\ASCIIfy.lnk'
if (Test-Path -LiteralPath $shortcut) {
    Remove-Item -LiteralPath $shortcut -Force
    Write-Host "Ярлык удалён: $shortcut"
}

$runKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
try {
    $command = (Get-ItemProperty -Path $runKey -Name 'ASCIIfy' -ErrorAction SilentlyContinue).ASCIIfy
    if ($command -and ($command -like "*$InstallDir*")) {
        Remove-ItemProperty -Path $runKey -Name 'ASCIIfy' -ErrorAction SilentlyContinue
        Write-Host 'Запись автозапуска ASCIIfy удалена.'
    }
} catch {
    Write-Warning "Не удалось проверить автозапуск: $_"
}

if ($RemoveSettings) {
    $data = Join-Path $env:APPDATA 'ASCIIfy'
    $logs = Join-Path $env:LOCALAPPDATA 'ASCIIfy\logs'
    foreach ($path in @($data, $logs)) {
        if (Test-Path -LiteralPath $path) {
            Remove-Item -LiteralPath $path -Recurse -Force
            Write-Host "Удалено: $path"
        }
    }
}

$resolvedTarget = [System.IO.Path]::GetFullPath($InstallDir).TrimEnd('\')
if (-not (Test-Path -LiteralPath $resolvedTarget)) {
    Write-Host 'Папка установки уже отсутствует.'
    exit 0
}
if ($resolvedTarget.Length -lt 12) {
    throw "Слишком короткий путь установки, отказуюсь удалять: $resolvedTarget"
}
if (-not (Test-Path -LiteralPath (Join-Path $resolvedTarget 'asciify.exe') -PathType Leaf)) {
    throw "В папке нет asciify.exe — это не папка установки ASCIIfy, отказуюсь удалять: $resolvedTarget"
}
Remove-Item -LiteralPath $resolvedTarget -Recurse -Force
Write-Host "ASCIIfy удалён из: $resolvedTarget"
