# Layo Windows 1-Line Installer
# Usage: irm https://raw.githubusercontent.com/TheDucklet/layo/main/packaging/install.ps1 | iex

$ErrorActionPreference = "Stop"

$repo = "TheDucklet/layo"
$asset = "layo-windows-x86_64.exe"
$installDir = Join-Path $env:LOCALAPPDATA "Layo"
$exePath = Join-Path $installDir "layo.exe"

Write-Host "Installing Layo..." -ForegroundColor Cyan

Stop-Process -Name layo -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force -Path $installDir | Out-Null

$baseUrl = "https://github.com/$repo/releases/latest/download"
$tmpExe = Join-Path $env:TEMP $asset
$tmpSums = Join-Path $env:TEMP "layo-SHA256SUMS.txt"

Invoke-WebRequest -Uri "$baseUrl/$asset" -OutFile $tmpExe
Invoke-WebRequest -Uri "$baseUrl/SHA256SUMS.txt" -OutFile $tmpSums

# Verify SHA256 checksum
$expectedLine = Get-Content $tmpSums | Where-Object { $_ -match $asset } | Select-Object -First 1
if ($expectedLine) {
    $expectedHash = ($expectedLine -split '\s+')[0].Trim().ToLower()
    $actualHash = (Get-FileHash -Path $tmpExe -Algorithm SHA256).Hash.ToLower()
    if ($actualHash -ne $expectedHash) {
        Remove-Item $tmpExe -Force -ErrorAction SilentlyContinue
        throw "SHA256 checksum mismatch! Expected $expectedHash, got $actualHash"
    }
    Write-Host "SHA256 verified: $actualHash" -ForegroundColor Green
}

Move-Item -Path $tmpExe -Destination $exePath -Force
Remove-Item $tmpSums -Force -ErrorAction SilentlyContinue

# Create Start Menu shortcut
$startMenu = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs\Layo.lnk"
$shell = New-Object -ComObject WScript.Shell
$shortcut = $shell.CreateShortcut($startMenu)
$shortcut.TargetPath = $exePath
$shortcut.WorkingDirectory = $installDir
$shortcut.Description = "Layo — Automatic Keyboard Layout Switcher"
$shortcut.Save()

Write-Host "Installed to $exePath" -ForegroundColor Green
Start-Process -FilePath $exePath
Write-Host "Layo is now running in your system tray!" -ForegroundColor Green
