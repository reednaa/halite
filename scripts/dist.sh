#!/bin/bash
set -euo pipefail
version=$1
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]
binary=$2
[[ "$("$binary" --version)" == "halite $version" ]]
lipo "$binary" -verify_arch arm64
mkdir -p target/dist
archive="halite-$version-aarch64-apple-darwin.tar.gz"
cp "$binary" target/dist/halite
tar -czf "target/dist/$archive" LICENSE README.md -C target/dist halite
cd target/dist
shasum -a 256 "$archive" > "$archive.sha256"
