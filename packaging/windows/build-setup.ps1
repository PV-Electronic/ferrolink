# Builds the Windows setup from a compiled ferrolink.exe and zips it, on a Windows machine with
# NSIS (makensis). Used by the release workflow and the "Windows setup" check workflow.
#
# Usage: powershell -File packaging/windows/build-setup.ps1 -Version 0.5.165 -Exe <ferrolink.exe> -OutDir <folder>
# Output: <OutDir>\FerroLink-<version>-windows-x64-setup.zip and .sha256
param(
    [Parameter(Mandatory)] [string] $Version,
    [Parameter(Mandatory)] [string] $Exe,
    [Parameter(Mandatory)] [string] $OutDir
)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$exe = (Resolve-Path $Exe).Path
New-Item -ItemType Directory -Force $OutDir | Out-Null
$out = (Resolve-Path $OutDir).Path
$number = ($Version -split '-')[0]
$setup = Join-Path $out "FerroLink-$Version-setup-x64.exe"

$makensis = Join-Path ${env:ProgramFiles(x86)} 'NSIS\makensis.exe'
if (-not (Test-Path $makensis)) { choco install nsis -y --no-progress; }
if (-not (Test-Path $makensis)) { throw 'makensis not found' }

# Absolute Windows paths for everything the script includes from outside its own folder.
# Relative paths in the script (icon, path.ps1) are relative to its own folder.
Push-Location $PSScriptRoot
try {
& $makensis -V2 "-DVERSION=$Version" "-DVERSION_NUMBER=$number" "-DEXE=$exe" "-DOUTFILE=$setup" "-DROOT=$root" ferrolink.nsi
if ($LASTEXITCODE -ne 0) { throw "makensis failed with exit code $LASTEXITCODE" }
} finally { Pop-Location }

$zip = Join-Path $out "FerroLink-$Version-windows-x64-setup.zip"
Compress-Archive -Path $setup -DestinationPath $zip -Force
Remove-Item $setup
$hash = (Get-FileHash $zip -Algorithm SHA256).Hash.ToLower()
"$hash  $(Split-Path $zip -Leaf)" | Set-Content -Encoding ascii "$zip.sha256"
Write-Host "wrote $zip"
