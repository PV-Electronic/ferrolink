#!/bin/sh
# Runs the same checks as CI before a release tag, so a tag never starts a red run.
# Usage: scripts/pre-release.sh [vX.Y.Z]   (the tag is optional; it is checked against Cargo.toml)
set -eu
cd "$(dirname "$0")/.."

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
if [ "${1:-}" ] && [ "$1" != "v$version" ]; then
  echo "tag $1 does not match Cargo.toml version $version" >&2
  exit 1
fi
if ! git diff --quiet || ! git diff --cached --quiet; then
  echo "uncommitted changes: commit them before tagging" >&2
  exit 1
fi
if ! grep -q "^## $version " docs/RELEASE-NOTES.md; then
  echo "docs/RELEASE-NOTES.md has no entry for $version" >&2
  exit 1
fi
# A full release shows its news on the main page; pre-releases (with "-") are exempt.
case "$version" in
  *-*) ;;
  *)
    if ! grep -q "^## What's new in $version\$" README.md; then
      echo "README.md has no section: ## What's new in $version" >&2
      exit 1
    fi
    ;;
esac

# The release workflow signs and notarises the macOS build and fails without these (docs/RELEASING.md).
if ! command -v gh >/dev/null 2>&1; then
  echo "gh is not installed: it is needed to check the signing secrets on GitHub" >&2
  exit 1
fi
if ! variables=$(gh variable list --json name --jq '.[].name') || ! secrets=$(gh secret list --json name --jq '.[].name'); then
  echo "cannot read the GitHub variables and secrets: check gh auth status" >&2
  exit 1
fi
missing=""
printf '%s\n' "$variables" | grep -qx MACOS_SIGN_IDENTITY || missing="$missing MACOS_SIGN_IDENTITY"
for name in MACOS_CERTIFICATE_P12 MACOS_CERTIFICATE_PASSWORD APPLE_ID APPLE_APP_PASSWORD; do
  printf '%s\n' "$secrets" | grep -qx "$name" || missing="$missing $name"
done
if [ -n "$missing" ]; then
  echo "missing on GitHub:$missing (docs/RELEASING.md)" >&2
  exit 1
fi

if command -v gitleaks >/dev/null 2>&1; then
  gitleaks git . --redact --no-banner -v
else
  echo "gitleaks is not installed: install it, CI runs the same secret scan" >&2
  exit 1
fi
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
echo "pre-release checks passed for $version"
