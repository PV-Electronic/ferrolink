#!/usr/bin/env bash
# Checks that the tools and libraries needed to build FerroLink are installed.
# Usage: ./scripts/check-dev-env.sh        Exit code 1 if a required item is missing.
set -u

missing=0
ok()   { printf '  \033[32mOK\033[0m       %-22s %s\n' "$1" "$2"; }
miss() { printf '  \033[31mMISSING\033[0m  %-22s %s\n' "$1" "$2"; [ "$3" = required ] && missing=1; }
opt()  { printf '  \033[33mOPTIONAL\033[0m %-22s %s\n' "$1" "$2"; }

check_cmd() { # name, command, required|optional, install hint
  if command -v "$2" >/dev/null 2>&1; then
    ok "$1" "$("$2" --version 2>/dev/null | head -n1)"
  elif [ "$3" = required ]; then miss "$1" "$4" required
  else opt "$1" "not found — $4"; fi
}

version_ge() { # a >= b for dotted versions
  [ "$(printf '%s\n%s\n' "$2" "$1" | sort -V | head -n1)" = "$2" ]
}

echo "FerroLink developer environment check ($(uname -s))"
echo
echo "Core tools"
check_cmd git git required "install Git 2.40+"
if command -v git >/dev/null 2>&1; then
  gv=$(git --version | awk '{print $3}')
  version_ge "$gv" "2.40" || miss "git >= 2.40" "found $gv" required
fi
check_cmd rustup rustup required "https://rustup.rs"
check_cmd cargo cargo required "installed with rustup"
if command -v rustc >/dev/null 2>&1; then
  rv=$(rustc --version | awk '{print $2}')
  if version_ge "$rv" "1.95.0"; then ok "rustc >= 1.95" "$rv"; else miss "rustc >= 1.95" "found $rv — run: rustup update stable" required; fi
fi
check_cmd cmake cmake required "macOS: brew install cmake · Debian: apt install cmake"
check_cmd "C compiler (cc)" cc required "macOS: xcode-select --install · Debian: apt install build-essential"
check_cmd pkg-config pkg-config "$([ "$(uname -s)" = Linux ] && echo required || echo optional)" "apt install pkg-config"

echo
echo "Cargo tools"
for t in deny audit; do
  if cargo "$t" --version >/dev/null 2>&1; then ok "cargo-$t" "$(cargo "$t" --version 2>/dev/null | head -n1)"
  else miss "cargo-$t" "cargo install --locked cargo-$t" required; fi
done
if cargo nextest --version >/dev/null 2>&1; then ok cargo-nextest "installed"; else opt cargo-nextest "cargo install --locked cargo-nextest"; fi
if command -v gitleaks >/dev/null 2>&1; then ok gitleaks "$(gitleaks version 2>/dev/null | head -n1)"
else miss gitleaks "macOS: brew install gitleaks · others: github.com/gitleaks/gitleaks (8.25+)" required; fi
check_cmd sccache sccache optional "cargo install --locked sccache (then export RUSTC_WRAPPER=sccache)"

echo
echo "Containers and agents"
if command -v docker >/dev/null 2>&1; then ok docker "$(docker --version)"
elif command -v podman >/dev/null 2>&1; then ok podman "$(podman --version)"
else opt "docker/podman" "needed for xrdp / OpenSSH integration tests"; fi
check_cmd claude claude optional "Claude Code CLI, needed to run the coordinator/agent workflow"

if [ "$(uname -s)" = Linux ]; then
  echo
  echo "Linux system libraries (pkg-config)"
  for lib in xkbcommon wayland-client x11 xcursor xrandr xi dbus-1 alsa; do
    if pkg-config --exists "$lib" 2>/dev/null; then ok "$lib" "$(pkg-config --modversion "$lib")"
    else miss "$lib" "see docs/ONBOARDING.md (Linux)" required; fi
  done
  if command -v vulkaninfo >/dev/null 2>&1 || ls /usr/share/vulkan/icd.d/*.json >/dev/null 2>&1; then ok vulkan "driver found"
  else opt vulkan "install mesa-vulkan-drivers (wgpu falls back to GL otherwise)"; fi
fi

if [ "$(uname -s)" = Darwin ]; then
  echo
  echo "macOS"
  if xcode-select -p >/dev/null 2>&1; then ok "Xcode CLT" "$(xcode-select -p)"; else miss "Xcode CLT" "xcode-select --install" required; fi
fi

echo
if [ -f Cargo.toml ]; then
  echo "Workspace found. Next: cargo fmt --all -- --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace"
else
  echo "No Cargo workspace yet (created by task T-000). Tools check only."
fi
if [ "$missing" -ne 0 ]; then echo; echo "Some required items are missing. See docs/ONBOARDING.md."; exit 1; fi
echo "All required items present."
