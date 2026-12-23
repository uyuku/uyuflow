#!/bin/sh
# Installs uyuflow for the current user, or below the folder given as the first argument.
set -eu
prefix="${1:-$HOME/.local}"
mkdir -p "$prefix"
cd "$(dirname "$0")"
cp -R bin share "$prefix/"
echo "Installed to $prefix. Make sure $prefix/bin is in PATH."
