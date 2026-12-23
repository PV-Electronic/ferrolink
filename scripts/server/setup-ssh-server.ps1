# FerroLink: turn on OpenSSH Server on Windows Server 2012 to 2025.
# Run it in an administrator PowerShell on the server. Running it again is safe.
& {
  $ErrorActionPreference = 'Stop'
  # Who may reach port 22. 'Any', or your own addresses: @('203.0.113.7', '10.0.0.0/8')
  $AllowFrom = 'Any'
  # Server without internet: the path of an OpenSSH-Win64.zip you copied to it.
  $ZipPath = ''
  $ZipUrl = 'https://github.com/PowerShell/Win32-OpenSSH/releases/latest/download/OpenSSH-Win64.zip'
  $who = [Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()
  if (-not $who.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    throw 'Run this in an administrator PowerShell.'
  }
  if (-not (Get-Service sshd -ErrorAction SilentlyContinue)) {
    # Server 2019 and newer: the feature that belongs to Windows.
    if (Get-Command Get-WindowsCapability -ErrorAction SilentlyContinue) {
      try {
        $feature = Get-WindowsCapability -Online -Name 'OpenSSH.Server*'
        if ($feature -and $feature.State -ne 'Installed') {
          Add-WindowsCapability -Online -Name $feature.Name | Out-Null
        }
      } catch {
        Write-Warning "The Windows feature could not be added ($($_.Exception.Message)). Using the download."
      }
    }
  }
  if (-not (Get-Service sshd -ErrorAction SilentlyContinue)) {
    # Server 2012, 2012 R2 and 2016: Microsoft's OpenSSH package.
    $target = Join-Path $env:ProgramFiles 'OpenSSH'
    if (Test-Path $target) { throw "$target exists, but there is no sshd service. Check that folder first." }
    $work = Join-Path $env:TEMP ('openssh-' + [guid]::NewGuid())
    New-Item -ItemType Directory -Path $work | Out-Null
    $zip = $ZipPath
    if (-not $zip) {
      $zip = Join-Path $work 'OpenSSH-Win64.zip'
      [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
      (New-Object Net.WebClient).DownloadFile($ZipUrl, $zip)
    }
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    [IO.Compression.ZipFile]::ExtractToDirectory($zip, (Join-Path $work 'files'))
    $files = Join-Path $work 'files\OpenSSH-Win64'
    # Nothing is installed unless every program is signed by Microsoft.
    foreach ($file in Get-ChildItem $files -Recurse -Include *.exe, *.dll) {
      $signature = Get-AuthenticodeSignature $file.FullName
      if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Subject -notlike '*O=Microsoft Corporation*') {
        throw "$($file.Name) is not signed by Microsoft. Nothing was installed."
      }
    }
    Copy-Item $files $target -Recurse
    & powershell.exe -NoProfile -ExecutionPolicy Bypass -File (Join-Path $target 'install-sshd.ps1')
    if ($LASTEXITCODE -ne 0) { throw 'install-sshd.ps1 failed.' }
    Remove-Item $work -Recurse -Force
  }
  Set-Service sshd -StartupType Automatic
  Start-Service sshd
  $name = 'OpenSSH-Server-In-TCP'
  if (-not (Get-NetFirewallRule -Name $name -ErrorAction SilentlyContinue)) {
    New-NetFirewallRule -Name $name -DisplayName 'OpenSSH Server (sshd)' -Direction Inbound -Protocol TCP -LocalPort 22 -Action Allow -RemoteAddress $AllowFrom | Out-Null
  } else {
    Set-NetFirewallRule -Name $name -Enabled True -Profile Any
    # 'Any' never widens a limit that is already set.
    if ("$AllowFrom" -ne 'Any') { Set-NetFirewallRule -Name $name -RemoteAddress $AllowFrom }
  }
  $allowed = (Get-NetFirewallRule -Name $name | Get-NetFirewallAddressFilter).RemoteAddress
  Write-Host "SSH server is $((Get-Service sshd).Status). Port 22 is open for: $($allowed -join ', ')" -ForegroundColor Green
  if ($allowed -contains 'Any') {
    Write-Warning 'Every address can reach port 22. On an internet server, set $AllowFrom and run this again.'
  }
}
