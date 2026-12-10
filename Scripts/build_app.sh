#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
DIST_DIR="$ROOT_DIR/dist"
APP_NAME="uyuflow.app"
APP_DIR="$DIST_DIR/$APP_NAME"

echo "==> Building EPANETMac (release)..."
cd "$ROOT_DIR"
swift build -c release

BIN_PATH="$(swift build -c release --show-bin-path)/EPANETMac"

echo "==> Generating AppIcon.icns..."
ICONSET_DIR="$DIST_DIR/AppIcon.iconset"
rm -rf "$ICONSET_DIR" "$APP_DIR"
mkdir -p "$DIST_DIR"
swift "$ROOT_DIR/Scripts/generate_icon.swift" "$ICONSET_DIR"
iconutil -c icns "$ICONSET_DIR" -o "$ROOT_DIR/Resources/AppIcon.icns"
rm -rf "$ICONSET_DIR"

echo "==> Assembling $APP_DIR..."
mkdir -p "$APP_DIR/Contents/MacOS"
mkdir -p "$APP_DIR/Contents/Resources/Samples"

cp "$BIN_PATH" "$APP_DIR/Contents/MacOS/EPANETMac"
cp "$ROOT_DIR/Resources/Info.plist" "$APP_DIR/Contents/Info.plist"
cp "$ROOT_DIR/Resources/AppIcon.icns" "$APP_DIR/Contents/Resources/AppIcon.icns"
cp "$ROOT_DIR/Resources/Samples/"*.inp "$APP_DIR/Contents/Resources/Samples/"
cp "$ROOT_DIR/Sources/CEPANET/LICENSE" "$APP_DIR/Contents/Resources/EPANET-LICENSE.txt"

chmod +x "$APP_DIR/Contents/MacOS/EPANETMac"

echo "==> Ad-hoc code signing $APP_NAME..."
codesign --force --deep --sign - "$APP_DIR"

echo "==> Installing to /Applications/$APP_NAME..."
rm -rf "/Applications/EPANET.app" "/Applications/$APP_NAME"
cp -R "$APP_DIR" "/Applications/$APP_NAME"
/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -f "/Applications/$APP_NAME" >/dev/null 2>&1 || true

echo "==> Done! App bundle created at: $APP_DIR and installed to /Applications/$APP_NAME"
du -sh "$APP_DIR"
