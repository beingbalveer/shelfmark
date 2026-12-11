# Releasing Shelfmark

Shelfmark releases are built by `.github/workflows/release.yml`, triggered by
pushing an annotated tag that matches the version in `Cargo.toml`. The workflow
produces one universal DMG (Apple Silicon + Intel), optionally signs and
notarizes it with a Developer ID, and publishes it with `SHA256SUMS`.

## Requirements

- An [Apple Developer Program](https://developer.apple.com/programs/) membership.
- A **Developer ID Application** certificate exported as a `.p12` file.
- An app-specific password for the Apple ID used with `notarytool`
  ([appleid.apple.com](https://appleid.apple.com) → Sign-In and Security →
  App-Specific Passwords).
- A repository admin to configure secrets.

## Secrets

| Secret | Required | Purpose |
| --- | --- | --- |
| `SIGN_ID` | For signed builds | Full codesign identity, e.g. `Developer ID Application: Balveer Dhanoriya (ABCDE12345)`. |
| `APPLE_ID` | For signed builds | Apple ID email used for notarization. |
| `APPLE_TEAM_ID` | For signed builds | 10-character Apple Developer Team ID. |
| `APPLE_APP_PASSWORD` | For signed builds | App-specific password for `notarytool`. |
| `APPLE_CERTIFICATE_P12` | For signed builds | Base64-encoded Developer ID Application certificate (`.p12`). |
| `APPLE_CERTIFICATE_PASSWORD` | For signed builds | Password used when exporting the `.p12`. |

Set them with `gh secret set`:

```bash
gh secret set SIGN_ID --body "Developer ID Application: Balveer Dhanoriya (ABCDE12345)"
gh secret set APPLE_ID --body "you@example.com"
gh secret set APPLE_TEAM_ID --body "ABCDE12345"
gh secret set APPLE_APP_PASSWORD --body "abcd-efgh-ijkl-mnop"
base64 < developer-id-application.p12 | tr -d '\n' | gh secret set APPLE_CERTIFICATE_P12
gh secret set APPLE_CERTIFICATE_PASSWORD --body "p12-export-password"
```

`APPLE_CERTIFICATE_P12` and `APPLE_CERTIFICATE_PASSWORD` are required because a
GitHub-hosted `macos-14` runner has no Developer ID certificate in its keychain.
The workflow imports the certificate into a temporary keychain and deletes the
keychain at the end of the job.

Signing is all-or-nothing: set every signing secret, or none. A partial
configuration fails the workflow before it builds anything. With no secrets the
release still publishes, but as an **unsigned, unnotarized** DMG with a warning
in the release notes and a Gatekeeper prompt on first launch.

## Cut a release

1. **Bump the version.**

   ```bash
   # Cargo.toml
   version = "0.3.0"
   ```

   Then update `Cargo.lock` (`cargo check`) and add a `CHANGELOG.md` entry.

2. **Merge to `main`.** The tag must point at a commit that is already on
   `main`, with CI green.

3. **Tag the release** from `main`, with an annotation (the workflow rejects
   lightweight tags because `--notes-from-tag` would produce empty notes):

   ```bash
   git switch main
   git pull --ff-only
   git tag -a v0.3.0 -m "Shelfmark 0.3.0"
   git push origin v0.3.0
   ```

4. **Watch the workflow.**

   ```bash
   gh run watch "$(gh run list --workflow release.yml --limit 1 --json databaseId --jq '.[0].databaseId')"
   ```

The workflow fails before building when the tag does not equal
`v$(Cargo.toml version)`, so fix the version or the tag rather than re-running.

## What the build produces

- `dist/Shelfmark.app` — universal Mach-O (`arm64` + `x86_64`), signed with the
  Developer ID when configured, notarized and stapled.
- `dist/Shelfmark-<version>.dmg` — compressed DMG containing the app and an
  `/Applications` symlink.
- `dist/SHA256SUMS` — SHA-256 of the DMG.

`CFBundleShortVersionString` comes from `Cargo.toml`;
`CFBundleVersion` is `GITHUB_RUN_NUMBER` in CI (override locally with
`SHELFMARK_BUILD_NUMBER`). `GITHUB_RUN_NUMBER` increases with every workflow
run, so each release gets a unique build number.

## Verify a release

```bash
shasum -a 256 -c SHA256SUMS
lipo -archs /Volumes/Shelfmark/Shelfmark.app/Contents/MacOS/Shelfmark   # arm64 x86_64
plutil -extract CFBundleShortVersionString raw /Volumes/Shelfmark/Shelfmark.app/Contents/Info.plist
plutil -extract CFBundleVersion raw /Volumes/Shelfmark/Shelfmark.app/Contents/Info.plist
codesign --verify --deep --strict --verbose=2 /Volumes/Shelfmark/Shelfmark.app
xcrun stapler validate /Volumes/Shelfmark/Shelfmark.app
spctl --assess --type open --context context:primary-signature -v Shelfmark-<version>.dmg
```

On a clean Mac, mount the DMG, drag the app to `/Applications`, and launch it.
A signed, notarized, stapled build opens without a Gatekeeper dialog.

## Local builds

`./scripts/bundle.sh` still builds the host architecture and ad-hoc signs; local
builds are not notarized. The release workflow uses the script's composable
modes:

```bash
# Build and sign only (SHELFMARK_SIGN_ID defaults to ad-hoc "-")
SHELFMARK_BINARY=target/universal/shelfmark ./scripts/bundle.sh --app-only

# Package the existing dist/Shelfmark.app; never builds or signs again
./scripts/bundle.sh --dmg-only
```

`--dmg-only` deliberately never re-signs: re-signing after `stapler staple`
would invalidate the ticket.

## Recovering from a failed release

If the workflow fails before publishing:

1. Inspect the failed step with `gh run view <run-id> --log-failed`.
2. Fix the cause on `main`.
3. Delete the tag locally and remotely, then re-tag the fixed commit:

   ```bash
   git tag -d v0.3.0
   git push origin :refs/tags/v0.3.0
   git tag -a v0.3.0 -m "Shelfmark 0.3.0"
   git push origin v0.3.0
   ```

If the GitHub Release was created but the artifact is wrong, delete it first:

```bash
gh release delete v0.3.0 --yes
```

Never re-run a failed release workflow for the same tag: `GITHUB_RUN_NUMBER`
changes, so the build number would no longer match the published artifact.
Always cut a new tag (or delete and recreate the same tag from a fixed commit).

## Unsigned fallback

Without Apple credentials the workflow publishes an unsigned DMG and adds a
warning to the release notes. Do not describe that build as notarized, and do
not claim Gatekeeper acceptance. Once the secrets are configured, cut a new tag
to publish a signed build.
