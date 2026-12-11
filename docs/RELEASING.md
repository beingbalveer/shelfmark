# Releasing Shelfmark

This is the manual release path for the current code. Tag-driven automation is
planned; this document will be updated when it lands.

## 1. Prepare the version

1. Pick the next [Semantic Versioning](https://semver.org) version.
2. Move the unreleased entries in `CHANGELOG.md` into a new section for that
   version with today's date.
3. Update `version` in `Cargo.toml`. Run `cargo build --release` (or
   `cargo check`) so `Cargo.lock` records the new package version.
4. Run the local checks:

   ```bash
   cargo fmt --check
   cargo clippy --all-targets --locked -- -D warnings
   cargo test --locked
   ```

5. Commit the version bump and changelog together.

## 2. Build the app and DMG

```bash
./scripts/bundle.sh
```

The script builds the release binary, writes an ad-hoc signed app with hardened
runtime to `dist/Shelfmark.app`, and creates
`dist/Shelfmark-<version>.dmg` containing that app plus an `/Applications`
shortcut. It also stamps the bundle version from `Cargo.toml`.

`bundle.sh` is not notarized and is not a Developer ID build. Use it for local
use; external distribution needs the signing steps below.

## 3. Sign with a Developer ID

Sign the app inside the bundle after `bundle.sh` has produced it:

```bash
codesign --force --deep --options runtime --timestamp \
  --sign "Developer ID Application: <Name> (<TEAM_ID>)" \
  dist/Shelfmark.app
codesign --verify --deep --strict --verbose=2 dist/Shelfmark.app
```

## 4. Notarize and staple

Create a zip for the notary service, submit it, then staple the ticket to the
app:

```bash
ditto -c -z -k dist/Shelfmark.app dist/Shelfmark.zip
xcrun notarytool submit dist/Shelfmark.zip --wait \
  --apple-id "<APPLE_ID>" --team-id "<TEAM_ID>" --password "<APP_SPECIFIC_PASSWORD>"
xcrun stapler staple dist/Shelfmark.app
xcrun stapler validate dist/Shelfmark.app
```

## 5. Rebuild the DMG

`bundle.sh` cuts its DMG before you sign, so that DMG contains the ad-hoc app.
Recreate it from the signed, stapled bundle (do not re-run `bundle.sh`, which
would replace the app):

```bash
rm -rf dist/dmg-staging
mkdir -p dist/dmg-staging
ditto dist/Shelfmark.app dist/dmg-staging/Shelfmark.app
ln -s /Applications dist/dmg-staging/Applications
hdiutil create -volname "Shelfmark" -srcfolder dist/dmg-staging -ov \
  -format UDZO "dist/Shelfmark-<version>.dmg"
rm -rf dist/dmg-staging
```

There are no `--app-only` / `--dmg-only` flags yet; split them out before
automating this flow.

## 6. Verify

```bash
spctl -a -vvv -t install dist/Shelfmark.app
hdiutil attach "dist/Shelfmark-<version>.dmg"
# Launch Shelfmark from the mounted volume, then:
hdiutil detach "/Volumes/Shelfmark"
shasum -a 256 "dist/Shelfmark-<version>.dmg" > dist/SHA256SUMS
```

A clean machine with no Developer ID trust override is the useful check: the
app should open without a Gatekeeper warning.

## 7. Tag and publish

Tag the commit that contains the version bump:

```bash
git tag -a v<version> -m "Shelfmark <version>"
git push origin main
git push origin v<version>
```

Create the GitHub release with the DMG and checksum:

```bash
gh release create "v<version>" \
  "dist/Shelfmark-<version>.dmg" dist/SHA256SUMS \
  --title "Shelfmark <version>" --notes-from-tag
```

## Automation

A tag-driven release workflow is planned: build a universal binary, sign,
notarize, staple, cut the DMG, publish checksums, and create the GitHub
release from `v*` tags. Update this document when that workflow exists.
