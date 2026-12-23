# Checks that the tools needed to build FerroLink on Windows are installed.
# Usage: pwsh -File scripts/check-dev-env.ps1     Exit code 1 if a required item is missing.
$ErrorActionPreference = 'SilentlyContinue'
$script:missing = $false

function Ok($name, $detail)   { Write-Host ("  OK       {0,-24} {1}" -f $name, $detail) -ForegroundColor Green }
function Miss($name, $hint, $required = $true) {
    if ($required) { Write-Host ("  MISSING  {0,-24} {1}" -f $name, $hint) -ForegroundColor Red; $script:missing = $true }
    else           { Write-Host ("  OPTIONAL {0,-24} {1}" -f $name, $hint) -ForegroundColor Yellow }
}
function Check-Cmd($name, $cmd, $required, $hint) {
    $c = Get-Command $cmd -ErrorAction SilentlyContinue
    if ($c) { $v = (& $cmd --version 2>$null | Select-Object -First 1); Ok $name $v }
    else { Miss $name $hint $required }
}

Write-Host "FerroLink developer environment check (Windows)`n"
Write-Host "Core tools"
Check-Cmd 'git' 'git' $true 'winget install Git.Git'
Check-Cmd 'rustup' 'rustup' $true 'https://rustup.rs (rustup-init.exe)'
Check-Cmd 'cargo' 'cargo' $true 'installed with rustup'
$rv = (rustc --version 2>$null) -split ' ' | Select-Object -Index 1
if ($rv) {
    if ([version]($rv -replace '-.*','') -ge [version]'1.95.0') { Ok 'rustc >= 1.95' $rv } else { Miss 'rustc >= 1.95' "found $rv - run: rustup update stable" }
    $host_triple = (rustc -vV | Select-String '^host:').ToString().Split(' ')[1]
    if ($host_triple -like '*-msvc') { Ok 'rust host (msvc)' $host_triple } else { Miss 'rust host (msvc)' "found $host_triple - use the MSVC toolchain" }
}
Check-Cmd 'cmake' 'cmake' $true 'winget install Kitware.CMake'
Check-Cmd 'nasm' 'nasm' $true 'winget install NASM.NASM (then reopen the terminal; nasm must be on PATH)'

# MSVC build tools via vswhere
$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
if (Test-Path $vswhere) {
    $vs = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property displayName
    if ($vs) { Ok 'MSVC C++ build tools' $vs } else { Miss 'MSVC C++ build tools' 'Install VS 2022 Build Tools, workload "Desktop development with C++"' }
} else { Miss 'Visual Studio Installer' 'Install VS 2022 Build Tools, workload "Desktop development with C++"' }

Write-Host "`nCargo tools"
foreach ($t in 'deny','audit') {
    if (cargo $t --version 2>$null) { Ok "cargo-$t" (cargo $t --version | Select-Object -First 1) } else { Miss "cargo-$t" "cargo install --locked cargo-$t" }
}
if (cargo nextest --version 2>$null) { Ok 'cargo-nextest' 'installed' } else { Miss 'cargo-nextest' 'cargo install --locked cargo-nextest' $false }
if (Get-Command gitleaks -ErrorAction SilentlyContinue) { Ok 'gitleaks' (gitleaks version) } else { Miss 'gitleaks' 'winget install Gitleaks.Gitleaks (8.25+)' $true }
Check-Cmd 'sccache' 'sccache' $false 'cargo install --locked sccache; then $env:RUSTC_WRAPPER="sccache"'

Write-Host "`nContainers and agents"
if (Get-Command docker -ErrorAction SilentlyContinue) { Ok 'docker' (docker --version) }
elseif (Get-Command podman -ErrorAction SilentlyContinue) { Ok 'podman' (podman --version) }
else { Miss 'docker/podman' 'needed for xrdp / OpenSSH integration tests' $false }
Check-Cmd 'claude' 'claude' $false 'Claude Code CLI, needed to run the coordinator/agent workflow'

Write-Host ''
if (Test-Path 'Cargo.toml') { Write-Host 'Workspace found. Next: cargo fmt --all -- --check; cargo clippy --workspace --all-targets -- -D warnings; cargo test --workspace' }
else { Write-Host 'No Cargo workspace yet (created by task T-000). Tools check only.' }
if ($script:missing) { Write-Host "`nSome required items are missing. See docs/ONBOARDING.md."; exit 1 }
Write-Host 'All required items present.'
