[CmdletBinding()]
param(
    [switch]$SkipBuild,
    [ValidatePattern('^[0-9]+\.[0-9]+\.[0-9]+(?:-[a-zA-Z0-9.]+)?$')]
    [string]$Version = '0.4.2'
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
$python = Join-Path $env:LOCALAPPDATA 'Programs\Python\Python314\python.exe'
if (-not (Test-Path -LiteralPath $python)) { $python = 'python' }
Set-Location $root

if (-not $SkipBuild) {
    cargo build --release --locked -p asciify
    if ($LASTEXITCODE -ne 0) { throw "cargo build --release завершился с кодом $LASTEXITCODE" }
}
$targetDir = Join-Path $root 'target'
if ($env:CARGO_TARGET_DIR) {
    $targetDir = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($env:CARGO_TARGET_DIR)
}
$releaseDir = Join-Path $targetDir 'release'
$exe = Join-Path $releaseDir 'asciify.exe'
if (-not (Test-Path -LiteralPath $exe -PathType Leaf)) {
    throw "Не найден $exe; сначала соберите release."
}
if ((Get-Item -LiteralPath $exe).VersionInfo.ProductVersion -ne $Version) {
    throw "Версия asciify.exe не совпадает с версией пакета $Version."
}

& $python 'scripts\generate-third-party-notices.py'
if ($LASTEXITCODE -ne 0) { throw 'Не удалось сгенерировать THIRD_PARTY_NOTICES.md' }

$name = "ASCIIfy-$Version-win-x64"
$dist = Join-Path $root 'dist'
$stage = Join-Path $dist $name
if (Test-Path -LiteralPath $stage) { Remove-Item -LiteralPath $stage -Recurse -Force }
New-Item -ItemType Directory -Force -Path (Join-Path $stage 'docs\licenses'), (Join-Path $stage 'assets\fonts') | Out-Null

Copy-Item -LiteralPath $exe -Destination (Join-Path $stage 'asciify.exe')
Copy-Item -LiteralPath 'README.md' -Destination (Join-Path $stage 'README.md')
Copy-Item -LiteralPath 'docs\preview.png' -Destination (Join-Path $stage 'docs\preview.png')
Copy-Item -LiteralPath 'packaging\README-PORTABLE.txt' -Destination (Join-Path $stage 'README-PORTABLE.txt')
Copy-Item -LiteralPath 'docs\licenses\THIRD_PARTY_NOTICES.md' -Destination (Join-Path $stage 'docs\licenses\THIRD_PARTY_NOTICES.md')
Copy-Item -LiteralPath 'docs\licenses\THIRD_PARTY_LICENSES.txt' -Destination (Join-Path $stage 'docs\licenses\THIRD_PARTY_LICENSES.txt')
Copy-Item -LiteralPath 'assets\fonts\OFL.txt' -Destination (Join-Path $stage 'assets\fonts\OFL.txt')
Copy-Item -LiteralPath 'assets\fonts\OFL-NotoSansSymbols2.txt' -Destination (Join-Path $stage 'assets\fonts\OFL-NotoSansSymbols2.txt')
foreach ($file in 'Install.ps1', 'Uninstall.ps1', 'Install.cmd', 'Uninstall.cmd') {
    Copy-Item -LiteralPath (Join-Path 'packaging' $file) -Destination (Join-Path $stage $file)
}

Copy-Item -LiteralPath 'assets\icons\asciify.ico' -Destination (Join-Path $stage 'assets\asciify-silver.ico')
$exeHash = (Get-FileHash -LiteralPath (Join-Path $stage 'asciify.exe') -Algorithm SHA256).Hash.ToLowerInvariant()
"ASCIIfy $Version`r`n" +
    "Platform: Windows 11 x64`r`n" +
    "asciify.exe SHA-256: $exeHash`r`n" |
    Set-Content -LiteralPath (Join-Path $stage 'VERSION.txt') -Encoding ASCII

$zip = Join-Path $dist "$name.zip"
if (Test-Path -LiteralPath $zip) { Remove-Item -LiteralPath $zip -Force }
Add-Type -AssemblyName System.IO.Compression.FileSystem
[System.IO.Compression.ZipFile]::CreateFromDirectory(
    $stage,
    $zip,
    [System.IO.Compression.CompressionLevel]::Optimal,
    $true
)
$zipHash = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToLowerInvariant()
"$zipHash  $name.zip" | Set-Content -LiteralPath "$zip.sha256" -Encoding ASCII
Write-Host "ZIP: $zip"
Write-Host "SHA-256: $zipHash"
Write-Host "Stage: $stage"

# Standalone per-user installer, with a distinct icon and the verified ZIP embedded.
$compiler = Join-Path $env:WINDIR 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'
$setup = Join-Path $dist "$name-Setup.exe"
$versionSource = Join-Path $releaseDir 'SetupVersion.cs'
$numericVersion = $Version.Split('-')[0] + '.0'
@"
using System.Reflection;
[assembly: AssemblyVersion("$numericVersion")]
[assembly: AssemblyFileVersion("$numericVersion")]
[assembly: AssemblyInformationalVersion("$Version")]
"@ | Set-Content -LiteralPath $versionSource -Encoding ASCII
& $compiler /nologo /target:winexe /platform:x64 /optimize+ /codepage:65001 /win32icon:assets\icons\setup.ico "/out:$setup" "/resource:$zip,portable.zip" /reference:System.IO.Compression.dll /reference:Microsoft.CSharp.dll packaging\Setup.cs $versionSource
if ($LASTEXITCODE -ne 0) { throw 'Не удалось собрать установщик' }
$setupHash = (Get-FileHash -LiteralPath $setup -Algorithm SHA256).Hash.ToLowerInvariant()
"$setupHash  $name-Setup.exe" | Set-Content -LiteralPath "$setup.sha256" -Encoding ASCII
Write-Host "Setup: $setup"
