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
cat > halite.rb <<RUBY
class Halite < Formula
  desc "Mine CREATE2 vanity addresses on Apple Silicon"
  homepage "https://github.com/reednaa/halite"
  url "https://github.com/reednaa/halite/releases/download/v$version/$archive"
  version "$version"
  sha256 "$(cut -d ' ' -f 1 "$archive.sha256")"
  license "MIT"

  depends_on arch: :arm64
  depends_on :macos

  def install
    bin.install "halite"
  end

  test do
    assert_match "0xcAFE", shell_output("#{bin}/halite --backend cpu --threads 1 --init-code 0x60006000f3 --start 0 --prefix cafe")
  end
end
RUBY
ruby -c halite.rb
