# Releasing

1. Write the section `## <version> ` in [RELEASE-NOTES.md](RELEASE-NOTES.md) and `## What's new in <version>` in
   [README.md](../README.md), with the version the commit will get, and commit; the tree must be clean.
2. Run `scripts/pre-release.sh v<version>`.
3. Tag `v<version>` and push the tag. CI, Integration and Release run on `v*` tags only.
4. The Release workflow publishes the files listed in [DOWNLOADS.md](DOWNLOADS.md), their checksums and `version.json`,
   which the app reads for **Check for updates**.
5. Check the result: `gh release view v<version>` shows it as latest with all files and the release notes; the README on
   GitHub shows the version.
6. Work through [testing/release-check.md](testing/release-check.md).

## Platforms

The Release workflow builds only Windows x64 and macOS universal. Linux (x64) and Windows on ARM are left out until
the owner asks for all platforms; then restore their entries in the build matrix of `release.yml`, with the step that
installs the Linux packages (same list as in `ci.yml`). CI and Integration still test on Linux.

## macOS signing and notarising

`FerroLink.app` and the disk image are signed with a Developer ID certificate, notarised by Apple and get the
tickets attached (`packaging/macos/sign.sh`). The release workflow needs, under Settings > Secrets and variables >
Actions:

| Name | Kind | Content |
|---|---|---|
| `MACOS_SIGN_IDENTITY` | variable | `Developer ID Application: <name> (<team id>)`, as `security find-identity -v -p codesigning` shows it |
| `MACOS_CERTIFICATE_P12` | secret | that certificate with its private key, exported from Keychain Access as `.p12`, base64 encoded |
| `MACOS_CERTIFICATE_PASSWORD` | secret | the password of the export |
| `APPLE_ID` | secret | the Apple ID of the developer account |
| `APPLE_APP_PASSWORD` | secret | an app-specific password named `ferrolink` of that Apple ID (account.apple.com) |

Export the certificate in **Keychain Access** (`open -a "Keychain Access"`): **login** > **My Certificates**, right-click
**Developer ID Application** > **Export**, format `.p12`, name `certificate-ferrolink`, on the desktop. Select only
this certificate: `security export` on the command line can only export all identities at once.

Set the values with `gh`, which asks for each secret without showing it:

```sh
gh variable set MACOS_SIGN_IDENTITY --body "Developer ID Application: <name> (<team id>)"
base64 -i ~/Desktop/certificate-ferrolink.p12 | gh secret set MACOS_CERTIFICATE_P12
gh secret set MACOS_CERTIFICATE_PASSWORD
gh secret set APPLE_ID
gh secret set APPLE_APP_PASSWORD
```

First check that `gh secret list` shows all four secrets. Only then delete `certificate-ferrolink.p12` from the desktop:
it holds the private signing key.

GitHub shows names only, so start the workflow by hand before the first tag (dry run: builds, signs and notarises,
publishes nothing). `scripts/pre-release.sh` checks that the variable and the secrets exist; a tag fails without the
variable.

A signed and notarised build on a Mac, with a profile stored once (it asks for the app-specific password):

```sh
xcrun notarytool store-credentials ferrolink --apple-id <apple id> --team-id <team id>
MACOS_NOTARY_PROFILE=ferrolink packaging/macos/build-universal.sh <version> target/installers/<version>/macos-universal
```

The version is `0.9.<build>` (`BUILD`, raised by the pre-commit hook). A failed tag stays; history is not rewritten.
CI and Integration can also be started by hand on `main` without a release.
