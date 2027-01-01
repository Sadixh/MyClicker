<#
.SYNOPSIS
  Installs, upgrades, starts and uninstalls the packaged MyClicker.

.DESCRIPTION
  For disposable machines only: it replaces an installed MyClicker and changes
  its settings, so it refuses to run outside GitHub Actions. It never starts
  clicking. CI runs it on the files it is about to upload.

.PARAMETER Dist
  Folder with the executable, the installer, the portable zip and SHA256SUMS.txt.

.PARAMETER Previous
  Installer of an older version, to test the upgrade from it.
#>
param([string]$Dist = "dist", [string]$Previous)
$ErrorActionPreference = "Stop"
if ($env:GITHUB_ACTIONS -ne "true") { throw "This replaces the installed MyClicker. It runs only on a disposable GitHub Actions machine." }

function Check([string]$What, $Ok) { if (-not $Ok) { throw "FAILED: $What" }; Write-Host "ok  $What" }
function WaitFor([int]$Seconds, [scriptblock]$Test) {
    for ($i = 0; $i -lt $Seconds * 4; $i++) { if (& $Test) { return $true }; Start-Sleep -Milliseconds 250 }
    return [bool](& $Test)
}
function Setup([string]$File) {
    $p = Start-Process $File -ArgumentList "/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART" -Wait -PassThru
    Check "$(Split-Path -Leaf $File) finished" ($p.ExitCode -eq 0)
}
# Starts a copy and waits for its window.
function Open([string]$File) {
    $p = Start-Process $File -PassThru
    Check "$(Split-Path -Leaf $File) shows its window" (WaitFor 20 { $p.Refresh(); $p.MainWindowHandle -ne 0 })
    return $p
}
function Close($Process) {
    [void]$Process.CloseMainWindow()
    Check "closing the window ends the program" ($Process.WaitForExit(10000))
}

$setup = (Get-Item "$Dist\MyClicker-*-windows-x64-setup.exe").FullName
$zip = (Get-Item "$Dist\MyClicker-*-windows-x64-portable.zip").FullName
$single = (Get-Item "$Dist\MyClicker-*-windows-x64.exe").FullName
$version = [regex]::Match($setup, "MyClicker-(.+)-windows").Groups[1].Value
$app = "$env:LOCALAPPDATA\Programs\MyClicker"
$exe = "$app\MyClicker.exe"
$settings = "$env:APPDATA\MyClicker\settings.json"
$entry = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\{58934A2E-00BD-41A0-BD5A-22DC7F03E39F}_is1"
$shortcut = "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\MyClicker.lnk"

foreach ($line in Get-Content "$Dist\SHA256SUMS.txt") {
    $hash, $name = $line -split "  ", 2
    Check "checksum of $name" ((Get-FileHash "$Dist\$name").Hash -eq $hash)
}

# Portable: with the marker it keeps its settings next to the program.
$portable = Join-Path $env:RUNNER_TEMP "myclicker-portable"
Expand-Archive $zip $portable
New-Item "$portable\myclicker.portable" | Out-Null
$want = (Get-FileHash $single).Hash
Check "the zip holds the same program" ((Get-FileHash "$portable\MyClicker.exe").Hash -eq $want)
Close (Open "$portable\MyClicker.exe")
Check "portable copy leaves the installed version's folder alone" (-not (Test-Path (Split-Path $settings)))

if ($Previous) {
    Setup $Previous
    New-Item -ItemType Directory -Force (Split-Path $settings) | Out-Null
    Copy-Item "$PSScriptRoot\testdata\settings-0.1.0.json" $settings
    [void](Open $exe)
}

Setup $setup
Check "a running copy was closed" (-not (Get-Process MyClicker -ErrorAction SilentlyContinue))
Check "installed program is the published one" ((Get-FileHash $exe).Hash -eq $want)
Check "uninstall entry says $version" ((Get-ItemProperty $entry).DisplayVersion -eq $version)
Check "Start menu shortcut" (Test-Path $shortcut)
Close (Open $exe)
if ($Previous) {
    Check "profiles survive the upgrade" ((Get-Content $settings -Raw) -match "Kept profile")
    Check "settings were readable" (-not (Get-ChildItem (Split-Path $settings) -Filter "settings.invalid-*"))
}

Start-Process "$app\unins000.exe" -ArgumentList "/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART" -Wait
Check "uninstall removes the program" (WaitFor 30 { -not (Test-Path $exe) })
Check "uninstall removes its entry" (WaitFor 10 { -not (Test-Path $entry) })
Check "uninstall removes the shortcut" (-not (Test-Path $shortcut))
if ($Previous) { Check "a silent uninstall keeps settings" (Test-Path $settings) }
