# Installs the pinned Inno Setup version for CI and prints the path of ISCC.exe.
#
# The installer comes from the official GitHub release and is checked against
# a fixed SHA-256 before it runs. Change both lines together when upgrading,
# and rebuild and retest the installer (docs/TESTING.md) with the new version.

$ErrorActionPreference = 'Stop'
$Version = '6.7.4'
$Sha256 = 'a549929319f9120716677c685535ca4671e4b937b5fdc87e2585f32d8eb30e8c'

$tag = 'is-' + $Version.Replace('.', '_')
$url = "https://github.com/jrsoftware/issrc/releases/download/$tag/innosetup-$Version.exe"
$dir = Join-Path $env:RUNNER_TEMP "innosetup-$Version"
$setup = Join-Path $env:RUNNER_TEMP "innosetup-$Version.exe"

Invoke-WebRequest -Uri $url -OutFile $setup -UseBasicParsing
$actual = (Get-FileHash -Algorithm SHA256 $setup).Hash.ToLowerInvariant()
if ($actual -ne $Sha256) { throw "Inno Setup download has SHA-256 $actual, expected $Sha256" }

$p = Start-Process -FilePath $setup -Wait -PassThru -ArgumentList @(
    '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/SP-', "/DIR=$dir", '/NOICONS'
)
if ($p.ExitCode -ne 0) { throw "Inno Setup installer exited with $($p.ExitCode)" }
$iscc = Join-Path $dir 'ISCC.exe'
if (-not (Test-Path $iscc)) { throw "ISCC.exe not found in $dir" }
$iscc
