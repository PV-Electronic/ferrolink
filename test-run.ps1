# Starts the newest Windows test build of this project and follows its log.
# The build is not installed: it runs from target\test-run.
# It uses its own settings folder, so your real connections are not touched.
#
# Usage: .\test-run.ps1 [-LogsOnly] [-Config <folder>]
# Stop with Ctrl+C: this ends the log view, the app keeps running.
param(
    [switch]$LogsOnly,
    [string]$Config = (Join-Path $HOME 'FerroLink-Test')
)
$ErrorActionPreference = 'Stop'

$logs = Join-Path $Config 'logs'
New-Item -ItemType Directory -Force -Path $logs | Out-Null

if (-not $LogsOnly) {
    $pattern = Join-Path $PSScriptRoot 'target\installers\*\windows-x64\ferrolink.exe'
    $newest = Get-Item $pattern -ErrorAction SilentlyContinue |
        Sort-Object LastWriteTime -Descending | Select-Object -First 1
    if (-not $newest) { throw "no test build found under $PSScriptRoot\target\installers" }
    $run = Join-Path $PSScriptRoot 'target\test-run'
    New-Item -ItemType Directory -Force -Path $run | Out-Null
    Copy-Item $newest.FullName -Destination $run -Force
    Write-Host "test build: $($newest.FullName)"
    Start-Process (Join-Path $run 'ferrolink.exe') -ArgumentList '--config', "`"$Config`"", '--debug'
}

Write-Host "settings: $Config"
Write-Host "logs:     $logs (Ctrl+C ends this view)"

# Every process writes its own file (launcher and each session), so all files are read.
$position = @{}
Get-ChildItem $logs -Filter *.log | ForEach-Object { $position[$_.FullName] = $_.Length }
while ($true) {
    foreach ($log in Get-ChildItem $logs -Filter *.log) {
        $from = [long]$position[$log.FullName]
        $stream = [IO.File]::Open($log.FullName, 'Open', 'Read', 'ReadWrite')
        try {
            if ($stream.Length -gt $from) {
                $null = $stream.Seek($from, 'Begin')
                $reader = New-Object IO.StreamReader($stream)
                Write-Host -NoNewline $reader.ReadToEnd()
                $position[$log.FullName] = $stream.Length
            }
        } finally {
            $stream.Dispose()
        }
    }
    Start-Sleep -Seconds 1
}
