#!/bin/bash
# Builds a universal uyuflow.app and a disk image. Run on macOS.
# Set SIGN_IDENTITY to a "Developer ID Application" certificate to sign for distribution.
set -euo pipefail
cd "$(dirname "$0")/../.."
version=$(cargo metadata --no-deps --format-version 1 | python3 -c 'import json,sys; print(next(p["version"] for p in json.load(sys.stdin)["packages"] if p["name"] == "uyuflow-app"))')
export MACOSX_DEPLOYMENT_TARGET=11.0
targets=(aarch64-apple-darwin x86_64-apple-darwin)
rustup target add "${targets[@]}"
for t in "${targets[@]}"; do cargo build --release --locked --package uyuflow-app --target "$t"; done

app=dist/uyuflow.app
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
lipo -create -output "$app/Contents/MacOS/uyuflow" target/{aarch64,x86_64}-apple-darwin/release/uyuflow
sed "s/@VERSION@/$version/g" packaging/macos/Info.plist > "$app/Contents/Info.plist"
cp packaging/macos/uyuflow.icns "$app/Contents/Resources/"
cp -R LICENSE NOTICE.md licenses "$app/Contents/Resources/"
codesign --force --options runtime --timestamp=none --sign "${SIGN_IDENTITY:--}" "$app"

image="dist/uyuflow-$version-macos-universal.dmg"
stage=$(mktemp -d)
cp -R "$app" "$stage/"
ln -s /Applications "$stage/Applications"
hdiutil create -volname uyuflow -srcfolder "$stage" -ov -format UDZO "$image"
rm -rf "$stage"
echo "Built $image"
