# Releasing

1. Write the section `## <version> ` in [RELEASE-NOTES.md](RELEASE-NOTES.md) and commit; the tree must be clean.
2. Run `scripts/pre-release.sh v<version>`.
3. Tag `v<version>` and push the tag. CI, Integration and Release run on `v*` tags only.
4. The Release workflow publishes the files listed in [DOWNLOADS.md](DOWNLOADS.md), their checksums and `version.json`,
   which the app reads for **Check for updates**.
5. Work through [testing/release-check.md](testing/release-check.md).

The version is `0.9.<build>` (`BUILD`, raised by the pre-commit hook). A failed tag stays; history is not rewritten.
CI and Integration can also be started by hand on `main` without a release.
