#!/usr/bin/env bash
# Release build of Helix for macOS:
#   Helix-<version>-macos-<arch>.dmg
#   Helix-<version>-macos-<arch>.zip   (the .app, for CI artifacts)
#
# The app is ad-hoc signed. A Developer ID signature and notarization are
# release-owner steps: set CODESIGN_IDENTITY to a "Developer ID Application"
# identity, and NOTARY_PROFILE to a notarytool keychain profile, to use them.
#
# Usage: tools/package/package-macos.sh [--out <dir>] [--skip-build]
set -euo pipefail

HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
REPO=$(cd "$HERE/../.." && pwd)
OUT="$REPO/target/package"
SKIP_BUILD=0
while [ $# -gt 0 ]; do
  case "$1" in
    --out) OUT=$2; shift 2 ;;
    --skip-build) SKIP_BUILD=1; shift ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done
[ "$(uname -s)" = Darwin ] || { echo "package-macos.sh runs on macOS" >&2; exit 1; }
command -v hdiutil >/dev/null || { echo "hdiutil not found" >&2; exit 1; }

VERSION=$(tr -d '[:space:]' < "$REPO/VERSION")
[ -n "$VERSION" ] || { echo "no version in $REPO/VERSION" >&2; exit 1; }
COMMIT=$(git -C "$REPO" rev-parse --short HEAD 2>/dev/null || echo local)
ARCH=$(uname -m)
TARGET="${CARGO_TARGET_DIR:-$REPO/target}"
NAME="Helix-$VERSION-$COMMIT-macos-$ARCH"
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
case "$TARGET" in
  /*) ;;
  *) TARGET="$REPO/$TARGET" ;;
esac
mkdir -p "$TARGET"
TARGET=$(cd "$TARGET" && pwd)

if [ "$SKIP_BUILD" = 0 ]; then
  export MACOSX_DEPLOYMENT_TARGET="${MACOSX_DEPLOYMENT_TARGET:-13.0}"
  export RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=$HOME=/user --remap-path-prefix=$REPO=/src --remap-path-prefix=$REPO/target=/target --remap-path-prefix=$TARGET=/target"
  export CFLAGS="${CFLAGS:-} -ffile-prefix-map=$HOME=/user -ffile-prefix-map=$REPO=/src"
  export CXXFLAGS="${CXXFLAGS:-} -ffile-prefix-map=$HOME=/user -ffile-prefix-map=$REPO=/src"
  (cd "$REPO" && cargo build --locked --release -p hydra-gpui)
fi

BIN="$TARGET/release/hydra"
[ -x "$BIN" ] || { echo "no release build at $BIN" >&2; exit 1; }

APP="$OUT/Helix.app"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$BIN" "$APP/Contents/MacOS/hydra"
cp "$REPO/packaging/macos/icon.icns" "$APP/Contents/Resources/icon.icns"
cp "$REPO/LICENSE" "$REPO/NOTICE" "$APP/Contents/Resources/"

# Optional sidecars: the app looks for them beside the executable. macOS
# builds have no torrent bridge yet, so only copy one when it exists.
for bridge in "$REPO"/crates/hydra-torrent/bridge/prebuilt/*macos*/lib/libhydra_torrent_bridge.dylib; do
  [ -f "$bridge" ] && cp "$bridge" "$APP/Contents/MacOS/"
done

python3 -I "$HERE/check-package.py" "$APP/Contents/MacOS" "$HOME"

cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>Helix</string>
  <key>CFBundleDisplayName</key><string>Helix</string>
  <key>CFBundleIdentifier</key><string>gg.helix.launcher</string>
  <key>CFBundleExecutable</key><string>hydra</string>
  <key>CFBundleIconFile</key><string>icon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundleVersion</key><string>$VERSION</string>
  <key>LSMinimumSystemVersion</key><string>13.0</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.games</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>CFBundleURLTypes</key>
  <array>
    <dict>
      <key>CFBundleURLName</key><string>Helix Launcher</string>
      <key>CFBundleURLSchemes</key><array><string>hydralauncher</string></array>
    </dict>
  </array>
</dict>
</plist>
PLIST

IDENTITY=${CODESIGN_IDENTITY:--}
if [ "$IDENTITY" = "-" ]; then
  codesign --force --deep --sign - "$APP" >/dev/null
else
  codesign --force --deep --options runtime --timestamp --sign "$IDENTITY" "$APP" >/dev/null
fi

ZIP="$OUT/$NAME.zip"
rm -f "$ZIP"
ditto -c -k --sequesterRsrc --keepParent "$APP" "$ZIP"

DMG="$OUT/$NAME.dmg"
rm -f "$DMG"
hdiutil create -volname "Helix" -srcfolder "$APP" -ov -format UDZO "$DMG" >/dev/null

if [ -n "${NOTARY_PROFILE:-}" ]; then
  xcrun notarytool submit "$DMG" --keychain-profile "$NOTARY_PROFILE" --wait
  xcrun stapler staple "$DMG"
fi

printf '%s\n' "$DMG ($(du -m "$DMG" | cut -f1) MB)" "$ZIP ($(du -m "$ZIP" | cut -f1) MB)"
