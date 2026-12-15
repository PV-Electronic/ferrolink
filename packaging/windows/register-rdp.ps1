# Registers or removes the per-user `.rdp` file association for FerroLink.
# Writes only HKEY_CURRENT_USER, so no administrator rights are needed.
# Keys and values follow packaging/windows/register-rdp.md.
#
# Usage (from the folder that contains ferrolink.exe):
#   powershell -ExecutionPolicy Bypass -File .\register-rdp.ps1            # register
#   powershell -ExecutionPolicy Bypass -File .\register-rdp.ps1 -Unregister
[CmdletBinding()]
param(
    [switch]$Unregister
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$classes = 'HKCU:\Software\Classes'
$progId = 'FerroLink.rdp'
$exe = Join-Path -Path $PSScriptRoot -ChildPath 'ferrolink.exe'

if ($Unregister) {
    # Remove the ProgID and the .rdp default value only if it still points at FerroLink.
    $progIdKey = Join-Path $classes $progId
    if (Test-Path -LiteralPath $progIdKey) {
        Remove-Item -LiteralPath $progIdKey -Recurse -Force
    }
    $extKey = Join-Path $classes '.rdp'
    if (Test-Path -LiteralPath $extKey) {
        $current = (Get-ItemProperty -LiteralPath $extKey -Name '(default)' -ErrorAction SilentlyContinue).'(default)'
        if ($current -eq $progId) {
            # Clear only the default value; other values and subkeys (for example OpenWithProgids) stay.
            Set-Item -LiteralPath $extKey -Value ''
            $remaining = Get-Item -LiteralPath $extKey
            $hasValues = @($remaining.GetValueNames() | Where-Object { $_ -ne '' }).Count -gt 0
            $hasSubKeys = $remaining.SubKeyCount -gt 0
            if (-not $hasValues -and -not $hasSubKeys) {
                Remove-Item -LiteralPath $extKey -Force
            }
        }
    }
    Write-Output 'FerroLink .rdp association removed for the current user.'
    return
}

if (-not (Test-Path -LiteralPath $exe)) {
    throw "ferrolink.exe not found beside this script: $exe"
}

$extKey = Join-Path $classes '.rdp'
$progIdKey = Join-Path $classes $progId
$commandKey = Join-Path $progIdKey 'shell\open\command'

New-Item -Path $extKey -Force | Out-Null
Set-ItemProperty -LiteralPath $extKey -Name '(default)' -Value $progId

New-Item -Path $progIdKey -Force | Out-Null
Set-ItemProperty -LiteralPath $progIdKey -Name '(default)' -Value 'RDP connection'

New-Item -Path $commandKey -Force | Out-Null
Set-ItemProperty -LiteralPath $commandKey -Name '(default)' -Value ('"{0}" "%1"' -f $exe)

Write-Output "FerroLink registered for .rdp files: $exe"
