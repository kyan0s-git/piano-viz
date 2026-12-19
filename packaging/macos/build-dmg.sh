#!/usr/bin/env bash
# Build piano-viz.app (universal: Apple silicon and Intel) and a DMG.
# usage: packaging/macos/build-dmg.sh [OUTDIR]   (run from the repo root, on macOS)
#
# Signing and notarization run when these are set (from a Developer ID):
#   MACOS_SIGN_IDENTITY   "Developer ID Application: Name (TEAMID)"
#   MACOS_NOTARY_PROFILE  a `xcrun notarytool store-credentials` profile
# Without them the app is ad-hoc signed: it runs, and Gatekeeper asks once.
set -euo pipefail
out="${1:-dist}"
mkdir -p "$out"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
rustup target add aarch64-apple-darwin x86_64-apple-darwin >/dev/null
for t in aarch64-apple-darwin x86_64-apple-darwin; do
  cargo build --release --bins --target "$t"
done
app="$out/piano-viz.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
for b in piano-viz pv; do
  lipo -create -output "$app/Contents/MacOS/$b" \
    "target/aarch64-apple-darwin/release/$b" "target/x86_64-apple-darwin/release/$b"
done
sed "s/@VERSION@/$version/g" packaging/macos/Info.plist > "$app/Contents/Info.plist"
cp packaging/icons/piano-viz.icns "$app/Contents/Resources/piano-viz.icns"
cp assets/grand.pvgrand "$app/Contents/Resources/grand.pvgrand"
if [ -n "${MACOS_SIGN_IDENTITY:-}" ]; then
  codesign --force --deep --options runtime --timestamp --sign "$MACOS_SIGN_IDENTITY" "$app"
else
  codesign --force --deep --sign - "$app"
fi
dmg="$out/piano-viz-$version.dmg"
rm -f "$dmg"
hdiutil create -volname piano-viz -srcfolder "$app" -ov -format UDZO "$dmg"
if [ -n "${MACOS_SIGN_IDENTITY:-}" ] && [ -n "${MACOS_NOTARY_PROFILE:-}" ]; then
  codesign --sign "$MACOS_SIGN_IDENTITY" --timestamp "$dmg"
  xcrun notarytool submit "$dmg" --keychain-profile "$MACOS_NOTARY_PROFILE" --wait
  xcrun stapler staple "$dmg"
fi
echo "wrote $dmg"
