# Starts the newest Windows test build of this project and follows its log.
# With -Build, or when there is no build yet, it first builds a release of the current source.
# The build is not installed: it runs from target\test-run.
# It uses its own settings folder, so your real connections are not touched.
#
# Usage: .\test-run.ps1 [-Build] [-LogsOnly] [-Config <folder>]
# Stop with Ctrl+C: this ends the log view, the app keeps running.
param(
    [switch]$Build,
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
    if ($Build -or -not $newest) {
        Push-Location $PSScriptRoot
        try {
            cargo build --release --locked -p ferrolink
            if ($LASTEXITCODE -ne 0) { throw 'the build failed (check the tools: scripts\check-dev-env.ps1)' }
            $line = Select-String -Path Cargo.toml -Pattern '^version = "([^"]+)"' | Select-Object -First 1
            $out = Join-Path $PSScriptRoot "target\installers\$($line.Matches[0].Groups[1].Value)\windows-x64"
            New-Item -ItemType Directory -Force -Path $out | Out-Null
            Copy-Item 'target\release\ferrolink.exe' -Destination $out -Force
            # Copy-Item keeps the time of the source: mark this one as the newest.
            $newest = Get-Item (Join-Path $out 'ferrolink.exe')
            $newest.LastWriteTime = Get-Date
        } finally {
            Pop-Location
        }
    }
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
