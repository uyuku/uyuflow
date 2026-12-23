#!/bin/bash
# Builds a tar archive with the program, its desktop entry and an install script. Run on Linux.
# Needs a C compiler; the program itself needs Vulkan or OpenGL, and GTK or an XDG portal for file dialogs.
set -euo pipefail
cd "$(dirname "$0")/../.."
version=$(cargo metadata --no-deps --format-version 1 | python3 -c 'import json,sys; print(next(p["version"] for p in json.load(sys.stdin)["packages"] if p["name"] == "uyuflow-app"))')
cargo build --release --locked --package uyuflow-app
name="uyuflow-$version-linux-$(uname -m)"
stage="dist/$name"
rm -rf "$stage"
install -D target/release/uyuflow "$stage/bin/uyuflow"
install -Dm644 packaging/linux/uyuflow.desktop "$stage/share/applications/uyuflow.desktop"
install -Dm644 assets/icon.png "$stage/share/icons/hicolor/512x512/apps/uyuflow.png"
mkdir -p "$stage/share/doc/uyuflow"
cp -R LICENSE NOTICE.md README.md CHANGELOG.md docs licenses "$stage/share/doc/uyuflow/"
install packaging/linux/install.sh "$stage/install.sh"
tar -C dist -czf "dist/$name.tar.gz" "$name"
echo "Built dist/$name.tar.gz"
